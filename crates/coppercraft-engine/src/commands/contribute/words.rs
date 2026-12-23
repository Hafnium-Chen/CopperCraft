//! The rules every text that leaves this computer is held to: links, file locations, prices, what
//! cannot be seen, and the project's name. They cannot find everything. What a person sees before
//! sending is the main protection; these stop what is easy to overlook.

use unicode_normalization::UnicodeNormalization;

/// Last words of a host name that is on someone's own network.
const PRIVATE_HOSTS: &[&str] = &[
    "local", "lan", "internal", "intern", "corp", "home", "localdomain", "localhost", "localnet", "intranet", "intra", "private", "test", "invalid", "arpa", "box", "workgroup", "lab", "nas", "office",
];

/// A web address anyone can open, with no sign-in, key or query in it.
pub fn public_link(link: &str) -> bool {
    let lower = link.to_ascii_lowercase();
    let Some(rest) = lower.strip_prefix("https://").or_else(|| lower.strip_prefix("http://")) else { return false };
    let host = rest.split('/').next().unwrap_or("");
    let (name, port) = host.split_once(':').unwrap_or((host, "80"));
    let last = name.rsplit('.').next().unwrap_or("");
    link.chars().all(|c| !c.is_whitespace() && !c.is_control() && !unseen(c) && !"\\?#;=@<>\"'`{}|^".contains(c))
        && !rest.contains("%40")
        && !rest.contains("%3d")
        && port.bytes().all(|c| c.is_ascii_digit())
        && name.contains('.')
        && !name.contains("..")
        && !name.starts_with('.')
        && last.len() > 1
        && last.chars().all(|c| c.is_ascii_alphabetic())
        && !PRIVATE_HOSTS.contains(&last)
        && !name.ends_with(".ts.net")
}

/// A datasheet link as it may be sent: without a sign-in, a query and a fragment. Empty when what
/// is left is not a public address.
pub fn datasheet(link: &str) -> String {
    let link = link.trim();
    let link = link.split(['?', '#', ';']).next().unwrap_or("");
    let Some((scheme, rest)) = link.split_once("://") else { return String::new() };
    let (host, path) = rest.split_at(rest.find('/').unwrap_or(rest.len()));
    let out = format!("{scheme}://{}{path}", host.rsplit('@').next().unwrap_or(""));
    if public_link(&out) { out } else { String::new() }
}

/// Characters that take no room, so that a reader does not see what is there.
fn unseen(c: char) -> bool {
    matches!(u32::from(c), 0xad | 0x34f | 0x61c | 0x115f..=0x1160 | 0x17b4..=0x17b5 | 0x180b..=0x180f | 0x200b..=0x200f | 0x2028..=0x202e | 0x2060..=0x206f | 0x3164 | 0xe000..=0xf8ff | 0xfe00..=0xfe0f | 0xfeff | 0xffa0 | 0xfff0..=0xfffb | 0x1d173..=0x1d17a | 0xe0000..)
}

/// Why `text` may not be sent.
pub fn private(text: &str) -> Option<&'static str> {
    if text.chars().any(|c| unseen(c) || c.is_control() && !matches!(c, '\n' | '\t' | '\r')) {
        return Some("holds characters that cannot be seen");
    }
    // Full-width letters and the like are read as the ordinary ones.
    let text: String = text.nfkc().collect();
    if money(&text) {
        return Some("holds a price");
    }
    let mut rest = String::new();
    for word in text.split_whitespace() {
        let bare = word.trim_matches(|c: char| "()[]<>,;:.\"'".contains(c));
        if public_link(bare) { continue } // it may have /home/ in it
        if link(bare) {
            return Some("holds a link that is private or has a sign-in, a key or a query in it");
        }
        rest += word;
        rest.push(' ');
    }
    place(&rest).then_some("names a file or folder")
}

/// A link that is not one of the public ones, an email address, or a computer on a private network.
fn link(word: &str) -> bool {
    if word.to_ascii_lowercase().starts_with("file:") {
        return false; // a place
    }
    let after_at = word.match_indices('@').any(|(i, _)| {
        let host: Vec<&str> = word[i + 1..].split(|c: char| !c.is_ascii_alphanumeric() && c != '.' && c != '-').next().unwrap_or("").split('.').collect();
        i > 0 && host.len() > 1 && host.iter().all(|l| !l.is_empty()) && host.last().is_some_and(|l| l.len() > 1 && l.bytes().all(|c| c.is_ascii_alphabetic()))
    });
    let host = word.split(['/', ':', '?', '#']).next().unwrap_or("").to_ascii_lowercase();
    let labels: Vec<&str> = host.split('.').collect();
    let private = labels.len() > 1 && labels.iter().all(|l| l.len() > 1) && PRIVATE_HOSTS.contains(labels.last().unwrap_or(&"")) && (labels.len() > 2 || host.len() < word.len());
    let query = word.split_once('?').is_some_and(|(_, q)| q.contains('='));
    word.contains("://") || after_at || private || query
}

/// Folders at the top of a disk. The first are never part of an ordinary text.
const ROOTS: &[&str] = &["users", "home", "volumes", "private", "mnt", "media", "root", "tmp", "var", "opt"];
const MORE_ROOTS: &[&str] = &["srv", "data", "net", "nfs", "smb", "share", "shares", "export", "etc", "usr", "work", "workspace", "workspaces", "projects", "project", "clients", "customers", "app", "storage", "backup", "nas", "cygdrive", "scratch", "documents", "documentos", "library", "applications", "run"];

fn place(text: &str) -> bool {
    let word = |c: char| c.is_alphanumeric() || "_-.".contains(c);
    // `\\computer\folder` before the slashes are made one kind.
    if text.match_indices("\\\\").any(|(i, _)| text[i + 2..].starts_with(char::is_alphanumeric)) {
        return true;
    }
    // `Clients\Acme\x`, `clients\x.pdf`; not `and\or`, nor the overbar of `R\E\S\E\T\`.
    let steps = |w: &str| {
        let s: Vec<&str> = w.split('\\').filter(|s| s.chars().filter(|c| c.is_alphanumeric()).count() > 1).collect();
        s.len() > 2 || s.len() == 2 && s[1].rsplit_once('.').is_some_and(|(n, e)| !n.is_empty() && (2..=8).contains(&e.len()))
    };
    if text.split(' ').any(steps) {
        return true;
    }
    let exact = text.replace('\\', "/");
    let lower = exact.to_lowercase();
    let home = std::env::var("HOME").or_else(|_| std::env::var("USERPROFILE")).unwrap_or_default().to_lowercase().replace('\\', "/");
    if home.len() > 3 && lower.contains(&home) || ["file:", "~/", "smb:", "afp:", "nfs:", ".ccprj", ".prjpcb", ".kicad_pro"].iter().any(|r| lower.contains(r)) {
        return true;
    }
    let before = |i: usize| lower[..i].chars().next_back();
    let apart = |i: usize| before(i).is_none_or(|c| !word(c));
    // A folder of the disk: `/srv/`, `(/home/sam`. In capitals `/DATA/CLK` is two signals.
    let rooted = lower.match_indices('/').any(|(i, _)| {
        let name = lower[i + 1..].split('/').next().unwrap_or("");
        let whole = lower[i + 1..].len() > name.len() && !name.contains(' ');
        let small = exact.get(i + 1..i + 1 + name.len()).is_some_and(|n| n.chars().any(char::is_lowercase));
        whole && (ROOTS.contains(&name) || apart(i) && small && MORE_ROOTS.contains(&name))
    });
    let share = lower.match_indices("//").any(|(i, _)| apart(i) && before(i) != Some('/') && lower[i + 2..].starts_with(char::is_alphanumeric) && before(i) != Some(':'));
    let drive = lower.match_indices(":/").any(|(i, _)| {
        let mut back = lower[..i].chars().rev();
        back.next().is_some_and(|c| c.is_ascii_lowercase()) && back.next().is_none_or(|c| !c.is_alphanumeric())
    });
    let up = lower.match_indices("../").any(|(i, _)| before(i) != Some('.'));
    // `$HOME/`, `${HOME}`, `$env:`, `%USERPROFILE%`.
    let dollar = lower.match_indices('$').any(|(i, _)| {
        let rest = &lower[i + 1..];
        let name = rest.trim_start_matches(['{', '(']);
        let end = name.find(|c: char| !c.is_ascii_alphanumeric() && c != '_').unwrap_or(name.len());
        end > 1 && name.starts_with(|c: char| c.is_ascii_lowercase()) && (rest.len() > name.len() || name[end..].starts_with(['/', ':']) || name[..end].starts_with("home"))
    });
    let percent = lower.split('%').collect::<Vec<_>>();
    let percent = percent.len() > 2 && percent[1..percent.len() - 1].iter().any(|n| n.len() > 1 && n.starts_with(|c: char| c.is_ascii_lowercase()) && n.bytes().all(|c| c.is_ascii_alphanumeric() || b"_()".contains(&c)));
    rooted || share || drive || up || dollar || percent
}

/// Codes that are a price beside any number, and those that are also a word or the start of a part
/// number (CAD, INR18650, GBP206), which need a decimal number.
const CODES: &[&str] = &["usd", "eur", "aud", "cny", "rmb", "jpy", "gbp", "chf", "nzd", "hkd", "twd", "ntd", "krw"];
const DECIMAL_CODES: &[&str] = &["cad", "inr", "sgd", "sek", "nok", "dkk", "pln", "czk", "huf", "brl", "mxn", "zar", "thb", "try", "ils"];

/// A currency sign, code or word, or the word price, beside a number.
fn money(text: &str) -> bool {
    let c: Vec<char> = text.chars().filter(|c| !c.is_whitespace()).collect();
    let number = |i: usize| c.get(i).is_some_and(char::is_ascii_digit) || c.get(i).is_some_and(|c| ".,".contains(*c)) && c.get(i + 1).is_some_and(char::is_ascii_digit);
    if c.iter().enumerate().any(|(i, ch)| "$€£¥₹¢₩₽₺₫₪฿₴₱".contains(*ch) && (number(i + 1) || i > 0 && c[i - 1].is_ascii_digit())) {
        return true;
    }
    let t = tokens(text);
    let text_at = |i: usize| t.get(i).map_or("", |t| t.text.as_str());
    let digits = |i: usize| text_at(i).starts_with(|c: char| c.is_ascii_digit() || ".,".contains(c));
    let decimal = |i: usize| digits(i) && text_at(i).contains(['.', ',']);
    (0..t.len()).any(|i| {
        let w = text_at(i);
        // Both neighbours: the token, and whether it touches this one.
        let mut near = [(i + 1, t.get(i + 1).is_some_and(|n| n.touches)), (i.wrapping_sub(1), t[i].touches)].into_iter();
        if CODES.contains(&w) {
            // `USD5`, `GBP 5` and `GBP5.00`, but GBP206 is a bridge rectifier.
            return near.any(|(n, touches)| decimal(n) || digits(n) && (!touches || ["usd", "eur"].contains(&w)));
        }
        if DECIMAL_CODES.contains(&w) {
            return near.any(|(n, _)| decimal(n));
        }
        if ["dollar", "dollars", "euro", "euros", "cent", "cents", "pence", "yen", "yuan", "rupees"].contains(&w) {
            return i > 0 && digits(i - 1);
        }
        if ["price", "prices", "cost", "costs", "msrp"].contains(&w) {
            let sign = [":", "="].contains(&text_at(i + 1));
            let at = i + 1 + usize::from(sign);
            // `low price 1.8V op amp` is about the volts.
            let alone = t.get(at + 1).is_none_or(|n| !n.text.starts_with(char::is_alphabetic) || ["each", "ea", "per", "at", "pcs", "for"].contains(&n.text.as_str()));
            return digits(at) && (sign || alone && w != "cost" && w != "costs");
        }
        false
    })
}

/// A run of letters, a number, or one other character, in lower case.
struct Token {
    text: String,
    /// No space before it.
    touches: bool,
}

fn tokens(text: &str) -> Vec<Token> {
    let mut out: Vec<Token> = vec![];
    let (mut last, mut space) = (' ', true);
    let all: Vec<char> = text.to_lowercase().chars().collect();
    for (i, &c) in all.iter().enumerate() {
        if c.is_whitespace() {
            space = true;
            continue;
        }
        let point = ".,".contains(c) && all.get(i + 1).is_some_and(char::is_ascii_digit);
        let kind = |c: char| if c.is_alphabetic() { 1 } else if c.is_ascii_digit() || ".,".contains(c) { 2 } else { 3 };
        let joins = !space && kind(c) == kind(last) && kind(c) != 3 && (!".,".contains(c) || point);
        match out.last_mut().filter(|_| joins) {
            Some(t) => t.text.push(c),
            None => out.push(Token { text: c.to_string(), touches: !space }),
        }
        (last, space) = (c, false);
    }
    out
}

/// A name of the project that a sent text may not hold: letters and digits only, in one case.
pub struct Name {
    pub shown: String,
    plain: String,
}

impl Name {
    /// None for a name that says nothing, such as Untitled; an error for one too short to look for.
    pub fn new(shown: &str) -> Result<Option<Name>, String> {
        let plain: String = folded(shown).into_iter().filter(|(c, _)| c.is_alphanumeric()).map(|(c, _)| c).collect();
        if plain.is_empty() || ["untitled", "project", "newproject", "board", "design"].contains(&plain.as_str()) {
            return Ok(None);
        }
        // A letter outside ASCII is worth two: two of them are a name in Chinese.
        if plain.chars().map(|c| if c.is_ascii() { 1 } else { 2 }).sum::<usize>() < 4 {
            return Err(shown.to_string());
        }
        Ok(Some(Name { shown: shown.to_string(), plain }))
    }

    /// Whether `text` has the name in it, in any case, with or without spaces and signs between.
    pub fn is_in(&self, text: &str) -> bool {
        let text: Vec<(char, bool)> = folded(text).into_iter().filter(|(c, _)| c.is_alphanumeric()).collect();
        let name: Vec<char> = self.plain.chars().collect();
        // A short name is also found inside other words, so there it must start one.
        text.windows(name.len()).any(|w| w.iter().map(|c| c.0).eq(name.iter().copied()) && (name.len() > 4 || w[0].1))
    }
}

/// `text` in lower case with composed letters and nothing unseen, each character with whether a
/// word starts at it: after a sign or a space, or as a capital after a small letter.
fn folded(text: &str) -> Vec<(char, bool)> {
    let mut out = vec![];
    let mut last = ' ';
    for c in text.nfkc().filter(|c| !unseen(*c)).collect::<String>().nfkc() {
        let starts = !last.is_alphanumeric() || c.is_uppercase() && last.is_lowercase() || c.is_ascii_digit() != last.is_ascii_digit();
        out.extend(c.to_lowercase().map(|c| (c, starts)));
        last = c;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_public_link_has_no_key_and_no_private_host() {
        for yes in ["https://www.ti.com/lit/ds/symlink/tlv9061.pdf", "https://example.com:8443/home/a.pdf", "http://example.com/a%20b,c.pdf"] {
            assert!(public_link(yes), "{yes}");
        }
        for no in ["", "a.pdf", "file:///Users/sam/a.pdf", "https://nas/a.pdf", "https://nas.local/a.pdf", "http://192.168.1.4/a.pdf", "http://[fe80::1]/a", "https://sam:pw@example.com/a.pdf", "https://sam%40x@example.com/", "https://example.com/a.pdf?rev=2", "https://example.com/a#b", "https://example.com/a b.pdf", "/Users/sam/a.pdf", "http://localhost/a.pdf", "https://pc.tail1.ts.net/a"] {
            assert!(!public_link(no), "{no}");
        }
    }

    #[test]
    fn a_name_is_folded_before_it_is_looked_for() {
        let is = |name: &str, text: &str| Name::new(name).unwrap().unwrap().is_in(text);
        assert!(is("Kestrel", "KESTREL") && is("Kestrel", "XYZkestrelPSU") && is("隼板", "for 隼板 2"));
        assert!(!is("Kestrel", "Kestre") && !is("Kestrel", ""));
        assert!(Name::new("Untitled").unwrap().is_none() && Name::new("  ").unwrap().is_none());
        assert_eq!(Name::new("X-1").err().as_deref(), Some("X-1"));
    }
}
