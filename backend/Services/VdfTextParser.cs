// Copyright (c) 2026 @uziii2208 — MIT License
// Clean-room Valve Data Format (VDF / ACF) recursive text parser

using System.Text;

namespace UziiiSteamManager.Services;

public sealed class VdfNode
{
    public string? Value { get; set; }
    public Dictionary<string, VdfNode> Children { get; } = new(StringComparer.OrdinalIgnoreCase);

    public VdfNode? this[string key] =>
        Children.TryGetValue(key, out var child) ? child : null;

    public string? GetString(string key, string? fallback = null) =>
        Children.TryGetValue(key, out var child) && child.Value is not null
            ? child.Value
            : fallback;

    public long GetLong(string key, long fallback = 0) =>
        long.TryParse(GetString(key), out var parsed) ? parsed : fallback;

    public int GetInt(string key, int fallback = 0) =>
        int.TryParse(GetString(key), out var parsed) ? parsed : fallback;

    public bool GetBool(string key, bool fallback = false)
    {
        var raw = GetString(key);
        if (raw is null)
            return fallback;
        return raw == "1" || string.Equals(raw, "true", StringComparison.OrdinalIgnoreCase);
    }
}

public static class VdfTextParser
{
    public static VdfNode ParseFile(string filePath)
    {
        if (!File.Exists(filePath))
            return new VdfNode();

        var content = File.ReadAllText(filePath, Encoding.UTF8);
        return Parse(content);
    }

    public static VdfNode Parse(string text)
    {
        var root = new VdfNode();
        if (string.IsNullOrWhiteSpace(text))
            return root;

        var idx = 0;
        ParseObjectBody(text, ref idx, root, stopAtClosingBrace: false);
        return root;
    }

    private static void ParseObjectBody(string src, ref int idx, VdfNode container, bool stopAtClosingBrace)
    {
        while (idx < src.Length)
        {
            SkipWhitespaceAndComments(src, ref idx);
            if (idx >= src.Length)
                break;

            var ch = src[idx];
            if (ch == '}')
            {
                idx++;
                if (stopAtClosingBrace)
                    return;
                continue;
            }

            var key = ReadToken(src, ref idx);
            if (key is null)
                break;

            SkipWhitespaceAndComments(src, ref idx);
            if (idx >= src.Length)
                break;

            if (src[idx] == '{')
            {
                idx++; // consume '{'
                if (!container.Children.TryGetValue(key, out var childObj))
                {
                    childObj = new VdfNode();
                    container.Children[key] = childObj;
                }
                ParseObjectBody(src, ref idx, childObj, stopAtClosingBrace: true);
            }
            else if (src[idx] == '}')
            {
                idx++;
                if (stopAtClosingBrace)
                    return;
            }
            else
            {
                var val = ReadToken(src, ref idx);
                container.Children[key] = new VdfNode { Value = val ?? string.Empty };
            }
        }
    }

    private static void SkipWhitespaceAndComments(string src, ref int idx)
    {
        while (idx < src.Length)
        {
            var c = src[idx];
            if (char.IsWhiteSpace(c))
            {
                idx++;
                continue;
            }

            if (c == '/' && idx + 1 < src.Length && src[idx + 1] == '/')
            {
                idx += 2;
                while (idx < src.Length && src[idx] != '\n' && src[idx] != '\r')
                    idx++;
                continue;
            }

            break;
        }
    }

    private static string? ReadToken(string src, ref int idx)
    {
        SkipWhitespaceAndComments(src, ref idx);
        if (idx >= src.Length)
            return null;

        if (src[idx] == '"')
        {
            idx++; // skip opening quote
            var sb = new StringBuilder();
            while (idx < src.Length)
            {
                var c = src[idx++];
                if (c == '\\' && idx < src.Length)
                {
                    var next = src[idx++];
                    sb.Append(next switch
                    {
                        'n' => '\n',
                        'r' => '\r',
                        't' => '\t',
                        '"' => '"',
                        '\\' => '\\',
                        _ => next
                    });
                }
                else if (c == '"')
                {
                    break;
                }
                else
                {
                    sb.Append(c);
                }
            }
            return sb.ToString();
        }

        var start = idx;
        while (idx < src.Length && !char.IsWhiteSpace(src[idx]) && src[idx] != '{' && src[idx] != '}' && src[idx] != '"')
        {
            idx++;
        }

        return idx > start ? src[start..idx] : null;
    }
}
