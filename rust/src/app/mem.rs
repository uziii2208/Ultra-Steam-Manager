//! `/proc/self/status` memory helpers for the `--mem-report` CLI flag.

/// Process memory counters read from `/proc/self/status` (values in KiB).
#[derive(Debug, Clone, PartialEq)]
pub struct MemStats {
    pub vm_rss_kb: u64,
    pub vm_hwm_kb: Option<u64>,
}

fn parse_kb_value(rest: &str) -> Option<u64> {
    let mut parts = rest.split_whitespace();
    let value = parts.next()?.parse::<u64>().ok()?;
    match parts.next() {
        Some(unit) if unit.eq_ignore_ascii_case("kb") => Some(value),
        _ => None,
    }
}

/// Parse `VmRSS:` and `VmHWM:` lines from `/proc/<pid>/status` text.
///
/// Returns `None` when `VmRSS:` is missing or malformed. Unknown lines are
/// ignored; a missing or malformed `VmHWM:` simply yields `None` for it.
pub fn parse_proc_status(status: &str) -> Option<MemStats> {
    let mut vm_rss_kb = None;
    let mut vm_hwm_kb = None;

    for line in status.lines() {
        if let Some(rest) = line.strip_prefix("VmRSS:") {
            vm_rss_kb = parse_kb_value(rest);
        } else if let Some(rest) = line.strip_prefix("VmHWM:") {
            vm_hwm_kb = parse_kb_value(rest);
        }
    }

    Some(MemStats {
        vm_rss_kb: vm_rss_kb?,
        vm_hwm_kb,
    })
}

/// Read the current process memory counters from `/proc/self/status`.
pub fn read_mem_stats() -> Option<MemStats> {
    let text = std::fs::read_to_string("/proc/self/status").ok()?;
    parse_proc_status(&text)
}

/// Format memory counters as compact JSON for `--mem-report`.
pub fn format_mem_report(stats: &MemStats) -> String {
    match stats.vm_hwm_kb {
        Some(hwm) => format!(r#"{{"vmRssKb":{},"vmHwmKb":{}}}"#, stats.vm_rss_kb, hwm),
        None => format!(r#"{{"vmRssKb":{},"vmHwmKb":null}}"#, stats.vm_rss_kb),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_proc_status_reads_vm_rss_and_vm_hwm() {
        let sample = "\
Name:\tultra-steam\n\
VmPeak:\t  204800 kB\n\
VmSize:\t  180000 kB\n\
VmHWM:\t   42000 kB\n\
VmRSS:\t   31456 kB\n\
RssAnon:\t   20000 kB\n\
Threads:\t4\n";
        let stats = parse_proc_status(sample).expect("should parse");
        assert_eq!(
            stats,
            MemStats {
                vm_rss_kb: 31456,
                vm_hwm_kb: Some(42000),
            }
        );
    }

    #[test]
    fn parse_proc_status_missing_vm_rss_returns_none() {
        let sample = "Name:\tultra-steam\nVmHWM:\t 42000 kB\nVmSize:\t 1 kB\n";
        assert_eq!(parse_proc_status(sample), None);
        assert_eq!(parse_proc_status(""), None);
        assert_eq!(parse_proc_status("VmRSS:\tnot-a-number kB\n"), None);
        assert_eq!(parse_proc_status("VmRSS:\t123 MB\n"), None);
    }

    #[test]
    fn parse_proc_status_without_vm_hwm_keeps_none() {
        let stats = parse_proc_status("VmRSS: 2048 kB\n").expect("should parse");
        assert_eq!(
            stats,
            MemStats {
                vm_rss_kb: 2048,
                vm_hwm_kb: None,
            }
        );
    }

    #[test]
    fn format_mem_report_round_trips_through_json() {
        let stats = MemStats {
            vm_rss_kb: 31456,
            vm_hwm_kb: Some(42000),
        };
        let json = format_mem_report(&stats);
        let parsed: serde_json::Value = serde_json::from_str(&json).expect("valid json");
        assert_eq!(parsed["vmRssKb"].as_u64(), Some(31456));
        assert_eq!(parsed["vmHwmKb"].as_u64(), Some(42000));

        let no_hwm = MemStats {
            vm_rss_kb: 1024,
            vm_hwm_kb: None,
        };
        let json = format_mem_report(&no_hwm);
        let parsed: serde_json::Value = serde_json::from_str(&json).expect("valid json");
        assert_eq!(parsed["vmRssKb"].as_u64(), Some(1024));
        assert!(parsed["vmHwmKb"].is_null());
    }

    #[test]
    fn read_mem_stats_returns_some_on_linux() {
        if cfg!(target_os = "linux") {
            let stats = read_mem_stats().expect("/proc/self/status should be readable");
            assert!(stats.vm_rss_kb > 0);
        }
    }
}
