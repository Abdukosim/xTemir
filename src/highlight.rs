//! Colours for plain terminal output: a server whose shell sends no colours
//! still shows its prompt, `ls -l`, errors, addresses and paths in the colours
//! of the scheme. It only changes how a row is drawn: nothing is sent to the
//! server, and a row in which the server set any colour stays as it is.

/// What a character is part of. The scheme gives each one its colour.
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub enum Hue {
    #[default]
    None,
    /// Dates and debug lines.
    Dim,
    Red,
    Green,
    Yellow,
    Blue,
    Cyan,
}

/// Longer rows are left alone after this many characters.
const MAX: usize = 1000;

/// Words that say how something went, in lower case.
const BAD: &[&str] = &[
    "error", "errors", "failed", "failure", "fatal", "critical", "denied", "panic", "emerg",
];
const WARN: &[&str] = &["warning", "warnings", "warn"];
const GOOD: &[&str] = &["success", "successful", "successfully", "succeeded"];
/// Only in capitals: `OK`, `INFO`; in lower case they are ordinary words.
const GOOD_CAPITAL: &[&str] = &["OK", "INFO", "NOTICE"];
const PHRASES: &[&str] = &[
    "permission denied",
    "command not found",
    "no such file or directory",
    "connection refused",
    "operation not permitted",
];
const MONTHS: &[&str] = &[
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

/// Gives each character of a row its hue. `first`: the row starts a line (it
/// is not the rest of a wrapped one), so a prompt or a listing can start here.
pub fn row(text: &[char], first: bool, out: &mut Vec<Hue>) {
    out.clear();
    out.resize(text.len(), Hue::None);
    let end = text.iter().rposition(|&c| c != ' ').map_or(0, |i| i + 1);
    let text = &text[..end.min(MAX)];
    if text.is_empty() {
        return;
    }
    if first {
        if let Some(command) = prompt(text, out) {
            // Words of a command are not messages: `grep error` stays plain.
            links(text, command, out);
            return;
        }
        if listing(text, out) {
            return;
        }
    }
    let start = if first { timestamp(text, out) } else { 0 };
    links(text, start, out);
    words(text, start, out);
}

fn fill(out: &mut [Hue], range: std::ops::Range<usize>, hue: Hue) {
    for h in &mut out[range] {
        *h = hue;
    }
}

fn name_char(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, '-' | '_' | '.')
}

/// `user@host:~/dir$ `, `[user@host dir]# `, `bash-5.1$ `, `switch#`.
/// Returns where the command starts.
fn prompt(text: &[char], out: &mut [Hue]) -> Option<usize> {
    let mut i = 0;
    // A Python environment: `(venv) `.
    if text[0] == '(' {
        let close = text.iter().take(40).position(|&c| c == ')')?;
        i = close + 1;
        while text.get(i) == Some(&' ') {
            i += 1;
        }
    }
    let bracket = text.get(i) == Some(&'[');
    if bracket {
        i += 1;
    }
    let run = |from: usize| {
        from + text[from.min(text.len())..]
            .iter()
            .take_while(|&&c| name_char(c))
            .count()
    };
    let over = |at: usize| text.get(at).is_none_or(|&c| c == ' ');
    let user = i..run(i);
    if user.is_empty() {
        return None;
    }
    if text.get(user.end) != Some(&'@') {
        // Without a user only the plainest form, or any text would match.
        let mut at = user.end;
        if text.get(at) == Some(&'(') {
            at += text[at..].iter().take(40).position(|&c| c == ')')? + 1;
        }
        let sign = matches!(text.get(at), Some('#' | '$' | '>'));
        if bracket || !sign || !over(at + 1) || user.len() < 2 || !text[i].is_alphabetic() {
            return None;
        }
        fill(out, i..at, Hue::Green);
        return Some(at + 1);
    }
    let host = user.end + 1..run(user.end + 1);
    if host.is_empty() {
        return None;
    }
    // The folder, up to the sign: one word at most.
    let mut at = host.end;
    if matches!(text.get(at), Some(':' | ' ')) {
        at += 1;
    }
    let folder_start = at;
    while at < text.len() && at < 200 && !matches!(text[at], ' ' | ']' | '#' | '$' | '%' | '>') {
        at += 1;
    }
    let folder = folder_start..at;
    if bracket {
        if text.get(at) != Some(&']') {
            return None;
        }
        at += 1;
    }
    if text.get(at) == Some(&' ') {
        at += 1;
    }
    if !matches!(text.get(at), Some('#' | '$' | '%' | '>')) || !over(at + 1) {
        return None;
    }
    let root = text[user.clone()].iter().copied().eq("root".chars());
    fill(out, user, if root { Hue::Red } else { Hue::Green });
    fill(out, host.start - 1..host.end, Hue::Green);
    fill(out, folder, Hue::Blue);
    Some(at + 1)
}

/// The start and end of every word.
fn tokens(text: &[char]) -> impl Iterator<Item = std::ops::Range<usize>> + '_ {
    let mut at = 0;
    std::iter::from_fn(move || {
        while text.get(at) == Some(&' ') {
            at += 1;
        }
        let start = at;
        while at < text.len() && text[at] != ' ' {
            at += 1;
        }
        (at > start).then_some(start..at)
    })
}

/// A row of `ls -l`: the date is dim, the name has the colour of its kind.
fn listing(text: &[char], out: &mut [Hue]) -> bool {
    let rights = text.len() > 12
        && matches!(text[0], '-' | 'd' | 'l' | 'c' | 'b' | 's' | 'p')
        && text[1..10]
            .iter()
            .all(|c| matches!(c, 'r' | 'w' | 'x' | '-' | 's' | 'S' | 't' | 'T'));
    if !rights {
        return false;
    }
    let digits = |r: &std::ops::Range<usize>, n: std::ops::RangeInclusive<usize>| {
        n.contains(&r.len()) && text[r.clone()].iter().all(char::is_ascii_digit)
    };
    // The date ends with a time or a year; the name is all that follows.
    let parts: Vec<_> = tokens(text).take(12).collect();
    let Some(last) = (5..parts.len()).find(|&i| {
        let p = &parts[i];
        text[p.clone()].contains(&':')
            || digits(p, 4..=4) && digits(&parts[i - 1], 1..=2) && !digits(&parts[i - 2], 1..=20)
    }) else {
        return false;
    };
    let mut name = last + 1;
    // `--time-style=full-iso` has the zone after the time: `+0500`.
    if parts
        .get(name)
        .is_some_and(|p| p.len() == 5 && matches!(text[p.start], '+' | '-'))
    {
        name += 1;
    }
    let Some(name) = parts.get(name).map(|p| p.start) else {
        return false;
    };
    let iso = text[parts[last - 1].clone()].contains(&'-');
    let date = parts[last - if iso { 1 } else { 2 }].start;
    fill(out, date..name, Hue::Dim);
    let hue = match text[0] {
        'd' => Hue::Blue,
        'l' => Hue::Cyan,
        '-' if text[1..10].iter().any(|c| matches!(c, 'x' | 's' | 't')) => Hue::Green,
        '-' => Hue::None,
        _ => Hue::Yellow,
    };
    let arrow = text[name..]
        .windows(4)
        .position(|w| w == [' ', '-', '>', ' ']);
    let end = match arrow {
        Some(n) if text[0] == 'l' => name + n,
        _ => text.len(),
    };
    fill(out, name..end, hue);
    true
}

/// A date and time at the start of a log line; returns where the rest starts.
fn timestamp(text: &[char], out: &mut [Hue]) -> usize {
    let open = usize::from(text[0] == '[');
    let fits = |at: usize, pattern: &str| {
        text.len() >= at + pattern.len()
            && pattern.chars().zip(&text[at..]).all(|(p, &c)| match p {
                '0' => c.is_ascii_digit(),
                '_' => c == ' ' || c.is_ascii_digit(),
                'T' => c == 'T' || c == ' ',
                p => c == p,
            })
    };
    let mut end = if fits(open, "0000-00-00T00:00:00") {
        open + 19
    } else if MONTHS
        .iter()
        .any(|m| m.chars().eq(text[open..].iter().copied().take(3)))
        && fits(open + 3, " _0 00:00:00")
    {
        open + 15
    } else {
        return 0;
    };
    // Parts of a second and the zone.
    while text
        .get(end)
        .is_some_and(|c| c.is_ascii_digit() || matches!(c, '.' | ',' | '+' | '-' | ':' | 'Z'))
    {
        end += 1;
    }
    if open == 1 && text.get(end) == Some(&']') {
        end += 1;
    }
    fill(out, 0..end, Hue::Dim);
    end
}

/// Web addresses, IP addresses and paths.
fn links(text: &[char], start: usize, out: &mut [Hue]) {
    let mut i = start;
    while i < text.len() {
        let before = if i == 0 { ' ' } else { text[i - 1] };
        let edge = matches!(
            before,
            ' ' | '"' | '\'' | '`' | '=' | '(' | '[' | '<' | ':' | ','
        );
        let c = text[i];
        let found =
            if c.is_ascii_digit() && !before.is_alphanumeric() && !matches!(before, '.' | '-') {
                ip(text, i)
            } else if edge && c.is_ascii_alphabetic() {
                url(text, i)
            } else if edge && matches!(c, '/' | '~') {
                path(text, i)
            } else {
                None
            };
        match found {
            Some(end) => {
                fill(out, i..end, Hue::Cyan);
                i = end;
            }
            None => i += 1,
        }
    }
}

/// The end of a word that may have a full stop or a comma after it.
fn word_end(text: &[char], from: usize) -> usize {
    let stop = |c: char| {
        matches!(
            c,
            ' ' | '"' | '\'' | '`' | '<' | '>' | '|' | ';' | ')' | ']'
        )
    };
    let mut end = from + text[from..].iter().take_while(|&&c| !stop(c)).count();
    while end > from && matches!(text[end - 1], '.' | ',' | ':' | '!' | '?') {
        end -= 1;
    }
    end
}

fn url(text: &[char], i: usize) -> Option<usize> {
    let scheme = text[i..]
        .iter()
        .take(8)
        .take_while(|c| c.is_ascii_alphabetic())
        .count();
    let rest = i + scheme;
    if scheme < 3 || !text[rest..].starts_with(&[':', '/', '/']) {
        return None;
    }
    let end = word_end(text, rest);
    (end > rest + 3).then_some(end)
}

fn path(text: &[char], i: usize) -> Option<usize> {
    let slash = if text[i] == '~' { i + 1 } else { i };
    if text.get(slash) != Some(&'/') {
        return None;
    }
    let ok = text
        .get(slash + 1)
        .is_some_and(|&c| name_char(c) || c == '*');
    if !ok {
        return None;
    }
    let mut end = word_end(text, slash);
    // `/etc/passwd:12: …` ends at the colon.
    if let Some(n) = text[slash..end].iter().position(|&c| c == ':' || c == ',') {
        end = slash + n;
    }
    Some(end)
}

/// `10.0.0.5`, with `:8080` or `/24` after it.
fn ip(text: &[char], i: usize) -> Option<usize> {
    let number = |from: usize, most: usize| -> Option<(usize, u32)> {
        let n = text[from.min(text.len())..]
            .iter()
            .take(most + 1)
            .take_while(|c| c.is_ascii_digit())
            .count();
        let value = text[from.min(text.len())..][..n]
            .iter()
            .fold(0, |v, c| v * 10 + c.to_digit(10).unwrap_or(0));
        (1..=most).contains(&n).then_some((from + n, value))
    };
    let mut at = i;
    for part in 0..4 {
        let (end, value) = number(at, 3)?;
        if value > 255 {
            return None;
        }
        at = end;
        if part < 3 {
            if text.get(at) != Some(&'.') {
                return None;
            }
            at += 1;
        }
    }
    // `1.2.3.4.5` and `1.2.3.4a` are versions, not addresses.
    let next = text.get(at).copied().unwrap_or(' ');
    if next.is_alphanumeric() || next == '.' && text.get(at + 1).is_some_and(char::is_ascii_digit) {
        return None;
    }
    match next {
        ':' => Some(number(at + 1, 5).map_or(at, |(end, _)| end)),
        '/' => Some(number(at + 1, 2).map_or(at, |(end, _)| end)),
        _ => Some(at),
    }
}

/// Errors, warnings and good news in the text that has no hue yet.
fn words(text: &[char], start: usize, out: &mut [Hue]) {
    let same = |from: usize, word: &str| {
        text.len() >= from + word.len()
            && word
                .chars()
                .zip(&text[from..])
                .all(|(w, c)| w == c.to_ascii_lowercase())
    };
    let mut i = start;
    while i < text.len() {
        if !text[i].is_ascii_alphabetic() || out[i] != Hue::None {
            i += 1;
            continue;
        }
        if let Some(p) = PHRASES.iter().find(|p| same(i, p)) {
            fill(out, i..i + p.len(), Hue::Red);
            i += p.len();
            continue;
        }
        let len = text[i..]
            .iter()
            .take_while(|c| c.is_alphanumeric() || matches!(c, '_' | '-' | '.' | '/' | '@'))
            .count();
        let end = i + len;
        // The sentence may end here.
        let mut len = len;
        while len > 1 && matches!(text[i + len - 1], '.' | '-' | '/') {
            len -= 1;
        }
        let is = |list: &[&str]| list.iter().any(|w| w.len() == len && same(i, w));
        let exact = |list: &[&str]| {
            list.iter()
                .any(|w| w.len() == len && w.chars().eq(text[i..i + len].iter().copied()))
        };
        let hue = if len > 12 {
            Hue::None
        } else if is(BAD) || exact(&["ERR", "CRIT"]) {
            Hue::Red
        } else if is(WARN) {
            Hue::Yellow
        } else if is(GOOD) || exact(GOOD_CAPITAL) {
            Hue::Green
        } else if exact(&["DEBUG", "TRACE"]) {
            Hue::Dim
        } else {
            Hue::None
        };
        if hue != Hue::None {
            fill(out, i..i + len, hue);
        }
        i = end;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The parts of a row that have a hue, as `text=Hue`.
    fn show(text: &str) -> String {
        let chars: Vec<char> = text.chars().collect();
        let mut out = Vec::new();
        row(&chars, true, &mut out);
        assert_eq!(out.len(), chars.len());
        let mut parts: Vec<(String, Hue)> = Vec::new();
        let mut last = Hue::None;
        for (c, h) in chars.iter().zip(&out) {
            if *h != Hue::None {
                match parts.last_mut() {
                    Some((t, p)) if p == h && last == *h => t.push(*c),
                    _ => parts.push((c.to_string(), *h)),
                }
            }
            last = *h;
        }
        let parts: Vec<String> = parts
            .iter()
            .map(|(t, h)| format!("{}={h:?}", t.trim_end()))
            .collect();
        parts.join(" | ")
    }

    #[test]
    fn prompts() {
        assert_eq!(
            show("root@srv01:/var/www# ls -la"),
            "root=Red | @srv01=Green | /var/www=Blue"
        );
        assert_eq!(
            show("deploy@srv01:~$ curl https://example.com/api"),
            "deploy@srv01=Green | ~=Blue | https://example.com/api=Cyan"
        );
        assert_eq!(
            show("[root@db log]# grep error /var/log/app.log"),
            "root=Red | @db=Green | log=Blue | /var/log/app.log=Cyan"
        );
        assert_eq!(show("(venv) ann@pc:~/x$"), "ann@pc=Green | ~/x=Blue");
        assert_eq!(show("bash-5.1$ id"), "bash-5.1=Green");
        assert_eq!(show("sw1(config)# end"), "sw1(config)=Green");
        for plain in [
            "mail ann@example.com today",
            "a > b",
            "total 48",
            "1> x",
            "costs 5$ now",
        ] {
            assert_eq!(show(plain), "", "{plain}");
        }
    }

    #[test]
    fn listings() {
        assert_eq!(
            show("drwxr-xr-x  2 www-data www-data 4096 Dec 26 14:02 html"),
            "Dec 26 14:02=Dim | html=Blue"
        );
        assert_eq!(
            show("-rwxr-xr-x  1 root     root     1204 Dec 24  2025 my tool.sh"),
            "Dec 24  2025=Dim | my tool.sh=Green"
        );
        assert_eq!(
            show("-rw-r--r--. 1 root root 612 2026-12-25 18:40 error.php"),
            "2026-12-25 18:40=Dim"
        );
        assert_eq!(
            show("lrwxrwxrwx 1 root root 7 Dec 20 09:11 bin -> usr/bin"),
            "Dec 20 09:11=Dim | bin=Cyan"
        );
        assert_eq!(
            show("crw-rw-rw- 1 root root 1, 3 Dec 20 09:11 null"),
            "Dec 20 09:11=Dim | null=Yellow"
        );
    }

    #[test]
    fn messages() {
        assert_eq!(
            show("2026-12-27 03:41:10 INFO  listening on 10.0.0.5:8080"),
            "2026-12-27 03:41:10=Dim | INFO=Green | 10.0.0.5:8080=Cyan"
        );
        assert_eq!(
            show("Dec  7 03:41:15 srv app[12]: ERROR connection failed: x"),
            "Dec  7 03:41:15=Dim | ERROR=Red | failed=Red"
        );
        assert_eq!(
            show("cat: /root/secret: Permission denied"),
            "/root/secret=Cyan | Permission denied=Red"
        );
        assert_eq!(show("Warning: disk is full."), "Warning=Yellow");
        for plain in [
            "my-error-page",
            "error_log",
            "version 1.2.3.4.5",
            "300.1.1.1",
            "and/or ok",
        ] {
            assert_eq!(show(plain), "", "{plain}");
        }
    }

    #[test]
    fn any_text_is_safe_and_quick() {
        // Every cut of odd rows, so that no index runs past the end.
        for text in [
            "[root@h d]# (x) ~/ / // http:// 1.2.3. 1.2.3.4: 1.2.3.4/",
            "drwxr-xr-x 1 a b 1 Dec 1 10:00 ",
            "[2026-12-27T03:41:10.123+05:00] ўзбек 漢字 @@ (((",
            "-rw-r--r-- : : : : : :",
        ] {
            let chars: Vec<char> = text.chars().collect();
            let mut out = Vec::new();
            for a in 0..chars.len() {
                for b in a..=chars.len() {
                    row(&chars[a..b], true, &mut out);
                    row(&chars[a..b], false, &mut out);
                }
            }
        }
        // A large screen of log lines takes a small part of a frame.
        let line: Vec<char> = "2026-12-27 03:41:10 INFO 10.0.0.5:80 /var/log/x failed "
            .chars()
            .cycle()
            .take(250)
            .collect();
        let mut out = Vec::new();
        let start = std::time::Instant::now();
        for _ in 0..80 {
            row(&line, true, &mut out);
        }
        let took = start.elapsed();
        println!("80 rows of 250: {took:?}");
        assert!(took < std::time::Duration::from_millis(100), "{took:?}");
    }
}
