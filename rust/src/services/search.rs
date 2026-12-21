//! Game search and fuzzy matching.

use std::cmp::Ordering;

use unicode_normalization::char::is_combining_mark;
use unicode_normalization::UnicodeNormalization;

use crate::models::{AchievementItem, GameItem};

pub const SCORE_APP_ID: i32 = 0;
pub const SCORE_EXACT: i32 = 10;
pub const SCORE_PREFIX: i32 = 20;
pub const SCORE_WORD_PREFIX: i32 = 30;
pub const SCORE_ACRONYM: i32 = 40;
pub const SCORE_SUBSTRING: i32 = 50;
pub const SCORE_TYPO: i32 = 60;

/// Normalize Vietnamese text for diacritic-insensitive matching.
///
/// NFKD-decomposes, strips combining marks, maps `đ`/`Đ` to `d`,
/// lowercases, collapses runs of whitespace to a single space, and trims.
pub fn normalize_vietnamese(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut pending_space = false;

    for ch in input.nfkd() {
        if is_combining_mark(ch) {
            continue;
        }
        let mapped = match ch {
            'đ' | 'Đ' => 'd',
            other => other,
        };
        for lower in mapped.to_lowercase() {
            if lower.is_whitespace() {
                pending_space = !out.is_empty();
            } else {
                if pending_space {
                    out.push(' ');
                    pending_space = false;
                }
                out.push(lower);
            }
        }
    }

    out
}

fn trim_leading_zeros(chars: &[char]) -> &[char] {
    let start = chars
        .iter()
        .position(|ch| *ch != '0')
        .unwrap_or(chars.len());
    &chars[start..]
}

/// Natural (numeric-aware) comparison of already-normalized character slices.
///
/// Unlike comparing normalized `String`s through [`normalize_vietnamese`] on
/// every comparison, callers can precompute each key's character slice once so
/// the sort comparator performs no allocations.
pub fn natural_cmp_chars(ac: &[char], bc: &[char]) -> Ordering {
    let mut ai = 0usize;
    let mut bi = 0usize;
    while ai < ac.len() && bi < bc.len() {
        let ad = ac[ai].is_ascii_digit();
        let bd = bc[bi].is_ascii_digit();
        if ad && bd {
            let a_start = ai;
            while ai < ac.len() && ac[ai].is_ascii_digit() {
                ai += 1;
            }
            let b_start = bi;
            while bi < bc.len() && bc[bi].is_ascii_digit() {
                bi += 1;
            }
            let a_num = &ac[a_start..ai];
            let b_num = &bc[b_start..bi];
            let a_trim = trim_leading_zeros(a_num);
            let b_trim = trim_leading_zeros(b_num);
            let ord = a_trim
                .len()
                .cmp(&b_trim.len())
                .then_with(|| a_trim.cmp(b_trim))
                .then_with(|| a_num.len().cmp(&b_num.len()));
            if ord != Ordering::Equal {
                return ord;
            }
        } else {
            if ac[ai] != bc[bi] {
                return ac[ai].cmp(&bc[bi]);
            }
            ai += 1;
            bi += 1;
        }
    }
    ac.len()
        .saturating_sub(ai)
        .cmp(&bc.len().saturating_sub(bi))
}

/// Character-based Levenshtein edit distance (two-row DP).
pub fn levenshtein(a: &str, b: &str) -> usize {
    let a_chars: Vec<char> = a.chars().collect();
    let b_chars: Vec<char> = b.chars().collect();
    levenshtein_chars(&a_chars, &b_chars)
}

fn levenshtein_chars(a: &[char], b: &[char]) -> usize {
    if a.is_empty() {
        return b.len();
    }
    if b.is_empty() {
        return a.len();
    }

    let mut prev: Vec<usize> = (0..=b.len()).collect();
    let mut curr = vec![0usize; b.len() + 1];

    for (i, ca) in a.iter().enumerate() {
        curr[0] = i + 1;
        for (j, cb) in b.iter().enumerate() {
            let cost = usize::from(ca != cb);
            let deletion = prev[j + 1] + 1;
            let insertion = curr[j] + 1;
            let substitution = prev[j] + cost;
            curr[j + 1] = deletion.min(insertion).min(substitution);
        }
        std::mem::swap(&mut prev, &mut curr);
    }

    prev[b.len()]
}

/// Levenshtein distance with an early exit when the strings are provably
/// farther apart than `max_dist`.
fn levenshtein_within(a: &str, b: &str, max_dist: usize) -> Option<usize> {
    let a_chars: Vec<char> = a.chars().collect();
    let b_chars: Vec<char> = b.chars().collect();
    if a_chars.len().abs_diff(b_chars.len()) > max_dist {
        return None;
    }
    let distance = levenshtein_chars(&a_chars, &b_chars);
    (distance <= max_dist).then_some(distance)
}

fn tokenize(normalized: &str) -> Vec<&str> {
    normalized
        .split(|c: char| c.is_whitespace() || matches!(c, '-' | '_' | ':' | '.' | '/'))
        .filter(|token| !token.is_empty())
        .collect()
}

fn every_token_prefix_of_word(query_norm: &str, name_norm: &str) -> bool {
    let query_tokens = tokenize(query_norm);
    if query_tokens.is_empty() {
        return false;
    }
    let name_words = tokenize(name_norm);
    query_tokens
        .iter()
        .all(|qt| name_words.iter().any(|word| word.starts_with(qt)))
}

pub fn score_game(query: &str, name: &str, app_id: i32) -> Option<i32> {
    let q = normalize_vietnamese(query);
    if q.is_empty() {
        return Some(SCORE_TYPO);
    }

    if q.chars().all(|c| c.is_ascii_digit()) {
        if let Ok(parsed) = q.parse::<i32>() {
            if parsed == app_id {
                return Some(SCORE_APP_ID);
            }
        }
    }

    let name_norm = normalize_vietnamese(name);
    if name_norm == q {
        return Some(SCORE_EXACT);
    }
    if name_norm.starts_with(&q) {
        return Some(SCORE_PREFIX);
    }
    if every_token_prefix_of_word(&q, &name_norm) {
        return Some(SCORE_WORD_PREFIX);
    }

    let name_words = tokenize(&name_norm);
    let acronym: String = name_words
        .iter()
        .filter_map(|word| word.chars().next())
        .collect();
    let q_nospace: String = q.chars().filter(|c| !c.is_whitespace()).collect();
    if !acronym.is_empty() && acronym.starts_with(&q_nospace) {
        return Some(SCORE_ACRONYM);
    }

    if name_norm.contains(&q) {
        return Some(SCORE_SUBSTRING);
    }

    let q_len = q.chars().count();
    if q_len >= 4 {
        let max_dist = if q_len < 8 { 1 } else { 2 };
        let word_match = name_words
            .iter()
            .any(|word| levenshtein_within(&q, word, max_dist).is_some());
        let whole_match = levenshtein_within(&q, &name_norm, max_dist).is_some();
        if word_match || whole_match {
            return Some(SCORE_TYPO);
        }
    }

    None
}

pub fn filter_games<'a>(query: &str, games: &'a [GameItem]) -> Vec<&'a GameItem> {
    if normalize_vietnamese(query).is_empty() {
        return games.iter().collect();
    }

    let mut scored: Vec<(&GameItem, i32, String)> = games
        .iter()
        .filter_map(|game| {
            score_game(query, &game.name, game.app_id)
                .map(|score| (game, score, game.name.to_lowercase()))
        })
        .collect();

    scored.sort_by(|a, b| a.1.cmp(&b.1).then_with(|| a.2.cmp(&b.2)));
    scored.into_iter().map(|(game, _, _)| game).collect()
}

pub fn score_achievement(query: &str, id: &str, name: &str, description: &str) -> Option<i32> {
    let q = normalize_vietnamese(query);
    if q.is_empty() {
        return Some(60);
    }

    let id_norm = normalize_vietnamese(id);
    if id_norm == q {
        return Some(0);
    }

    let name_norm = normalize_vietnamese(name);
    if name_norm == q {
        return Some(10);
    }
    if name_norm.starts_with(&q) {
        return Some(20);
    }
    if every_token_prefix_of_word(&q, &name_norm) {
        return Some(30);
    }

    let desc_norm = normalize_vietnamese(description);
    if desc_norm.contains(&q) {
        return Some(40);
    }
    if name_norm.contains(&q) || desc_norm.contains(&q) {
        return Some(50);
    }
    if id_norm.contains(&q) {
        return Some(55);
    }

    None
}

pub fn filter_achievements<'a>(
    query: &str,
    items: &'a [AchievementItem],
) -> Vec<&'a AchievementItem> {
    if normalize_vietnamese(query).is_empty() {
        return items.iter().collect();
    }

    let mut scored: Vec<(&AchievementItem, i32)> = items
        .iter()
        .filter_map(|item| {
            score_achievement(query, &item.id, &item.name, &item.description)
                .map(|score| (item, score))
        })
        .collect();

    scored.sort_by_key(|(_, score)| *score);
    scored.into_iter().map(|(item, _)| item).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{AchievementItem, GameItem};

    fn game(app_id: i32, name: &str) -> GameItem {
        GameItem {
            app_id,
            name: name.into(),
            playtime_minutes: 0,
            last_played_unix: 0,
            achievements_unlocked: None,
            achievements_total: None,
            card_drops_remaining: None,
            cover_url: None,
            header_url: None,
            hero_url: None,
        }
    }
    fn ach(id: &str, name: &str, desc: &str) -> AchievementItem {
        AchievementItem {
            id: id.into(),
            bit_index: 0,
            stat_id: 0,
            name: name.into(),
            description: desc.into(),
            icon_unlocked: String::new(),
            icon_locked: String::new(),
            achieved: false,
            unlock_time_unix: 0,
            global_percent: None,
            hidden: false,
            protected_by_server: false,
        }
    }

    #[test]
    fn normalizes_vietnamese_diacritics_and_case() {
        assert_eq!(
            normalize_vietnamese("  Sơn Mài Hoàng Kim  "),
            "son mai hoang kim"
        );
        assert_eq!(normalize_vietnamese("ĐƯỜNG"), "duong");
        let nfd = "So\u{031b}n Ma\u{0300}i"; // decomposed forms
        assert_eq!(normalize_vietnamese(nfd), "son mai");
    }

    #[test]
    fn normalizes_whitespace_and_empty_input() {
        assert_eq!(normalize_vietnamese(""), "");
        assert_eq!(normalize_vietnamese("   \t\n  "), "");
        assert_eq!(normalize_vietnamese("Đường   Đua\tSố"), "duong dua so");
        assert_eq!(normalize_vietnamese("đ"), "d");
        assert_eq!(normalize_vietnamese("Đ"), "d");
    }

    #[test]
    fn levenshtein_is_char_based() {
        assert_eq!(levenshtein("kitten", "sitting"), 3);
        assert_eq!(levenshtein("", "abc"), 3);
        assert_eq!(levenshtein("abc", "abc"), 0);
        // Two multi-byte chars vs two different multi-byte chars.
        assert_eq!(levenshtein("đồ", "đà"), 1);
        assert_eq!(levenshtein("đường", "duong"), 3);
    }

    #[test]
    fn ranks_exact_and_prefix_before_typos() {
        let games = vec![
            game(730, "Counter-Strike 2"),
            game(10, "Cyberpunk 2077"),
            game(20, "Cyber Chase"),
            game(30, "Grand Theft Auto V"),
        ];
        let r = filter_games("cyber", &games);
        let names: Vec<_> = r.iter().map(|g| g.name.as_str()).collect();
        assert_eq!(names, vec!["Cyber Chase", "Cyberpunk 2077"]);
        let r = filter_games("gta", &games);
        assert_eq!(r[0].app_id, 30);
        let r = filter_games("730", &games);
        assert_eq!(r[0].app_id, 730);
        let r = filter_games("cybeprunk", &games); // typo
        assert_eq!(r[0].name, "Cyberpunk 2077");
        assert_eq!(filter_games("", &games).len(), 4);
        assert!(filter_games("zzzzzz", &games).is_empty());
    }

    #[test]
    fn game_scoring_tiers_and_ordering() {
        assert_eq!(score_game("", "Anything", 1), Some(SCORE_TYPO));
        assert_eq!(score_game("   ", "Anything", 1), Some(SCORE_TYPO));
        assert_eq!(
            score_game("730", "Counter-Strike 2", 730),
            Some(SCORE_APP_ID)
        );
        assert_eq!(
            score_game("cyberpunk 2077", "Cyberpunk 2077", 10),
            Some(SCORE_EXACT)
        );
        assert_eq!(
            score_game("cyber", "Cyberpunk 2077", 10),
            Some(SCORE_PREFIX)
        );
        assert_eq!(
            score_game("chase", "Cyber Chase", 20),
            Some(SCORE_WORD_PREFIX)
        );
        assert_eq!(
            score_game("gta", "Grand Theft Auto V", 30),
            Some(SCORE_ACRONYM)
        );
        assert_eq!(
            score_game("rike", "Counter-Strike 2", 730),
            Some(SCORE_SUBSTRING)
        );
        // Vietnamese query without diacritics matches accented name.
        assert_eq!(score_game("duong", "Đường Đua", 1), Some(SCORE_PREFIX));
        assert_eq!(score_game("dua", "Đường Đua", 1), Some(SCORE_WORD_PREFIX));
        // Typo tolerance thresholds.
        assert_eq!(score_game("cybr", "Cyber", 1), Some(SCORE_TYPO));
        assert_eq!(score_game("cyb", "Zyxwvut", 1), None);
        assert_eq!(score_game("zzzzzz", "Cyberpunk", 1), None);

        // Exact/prefix rank above substring above typo.
        let games = vec![game(1, "Cybex"), game(2, "Cyber"), game(3, "Xcyberx")];
        let r = filter_games("cyber", &games);
        let ids: Vec<_> = r.iter().map(|g| g.app_id).collect();
        assert_eq!(ids, vec![2, 3, 1]);
    }

    #[test]
    fn filter_games_empty_query_preserves_order_and_distance_ranking() {
        let games = vec![game(5, "Zeta"), game(2, "Alpha"), game(9, "Mu")];
        let r = filter_games("   ", &games);
        let ids: Vec<_> = r.iter().map(|g| g.app_id).collect();
        assert_eq!(ids, vec![5, 2, 9]);

        // Longer query uses distance <= 2.
        let games = vec![game(1, "Cyberpunk 2077"), game(2, "Unrelated")];
        let r = filter_games("cybeprunk", &games);
        assert_eq!(r.len(), 1);
        assert_eq!(r[0].app_id, 1);
    }

    #[test]
    fn achievement_search_matches_name_desc_id() {
        let items = vec![
            ach("ACH_ONE", "First Steps", "Finish the tutorial"),
            ach("ACH_TWO", "Tutorial Master", "Complete all lessons"),
        ];
        let r = filter_achievements("tutorial", &items);
        assert_eq!(r.len(), 2);
        let r = filter_achievements("ACH_ONE", &items);
        assert_eq!(r[0].id, "ACH_ONE");
        let r = filter_achievements("lessons", &items);
        assert_eq!(r[0].id, "ACH_TWO");
        assert_eq!(filter_achievements("", &items).len(), 2);
    }

    #[test]
    fn achievement_scoring_tiers_and_stability() {
        assert_eq!(score_achievement("", "ID", "Name", "Desc"), Some(60));
        assert_eq!(score_achievement("   ", "ID", "Name", "Desc"), Some(60));
        assert_eq!(
            score_achievement("ach_one", "ACH_ONE", "Name", "Desc"),
            Some(0)
        );
        assert_eq!(
            score_achievement("first steps", "ACH", "First Steps", "Desc"),
            Some(10)
        );
        assert_eq!(
            score_achievement("first", "ACH", "First Steps", "Desc"),
            Some(20)
        );
        assert_eq!(
            score_achievement("steps", "ACH", "First Steps", "Desc"),
            Some(30)
        );
        assert_eq!(
            score_achievement("tutorial", "ACH", "Name", "Finish the tutorial"),
            Some(40)
        );
        assert_eq!(
            score_achievement("steps", "ACH", "First Steps", "Desc"),
            Some(30)
        );
        assert_eq!(
            score_achievement("irst", "ACH", "First Steps", "Desc"),
            Some(50)
        );
        assert_eq!(
            score_achievement("ch_", "ACH_ONE", "Name", "Desc"),
            Some(55)
        );
        assert_eq!(score_achievement("zzzz", "ACH_ONE", "Name", "Desc"), None);

        // Vietnamese-insensitive achievement matching.
        assert_eq!(score_achievement("duong", "ACH", "Đường Đua", ""), Some(20));

        // Stable ordering for equal scores preserves input order.
        let items = vec![
            ach("A1", "Same Name", "d1"),
            ach("A2", "Same Name", "d2"),
            ach("A3", "Same Name", "d3"),
        ];
        let r = filter_achievements("same name", &items);
        let ids: Vec<_> = r.iter().map(|a| a.id.as_str()).collect();
        assert_eq!(ids, vec!["A1", "A2", "A3"]);

        let r = filter_achievements("  ", &items);
        let ids: Vec<_> = r.iter().map(|a| a.id.as_str()).collect();
        assert_eq!(ids, vec!["A1", "A2", "A3"]);
    }
}
