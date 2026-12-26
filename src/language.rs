// This file is part of Arioso Studio, which is free software under the GNU General Public License, version 3.
// It comes with no warranty.
// If you did not get a copy of the licence with this file, see https://www.gnu.org/licenses/.

//! The language that the studio speaks.
//!
//! The texts are written in English in the code, and each language has a catalogue with the translation of each text.
//! A catalogue is a `.po` file of the folder `po`, the usual format of translators, and it is built into the program.
//! A text that has no translation stays in English.
//!
//! The code asks for a text in one of these ways:
//!
//! - [`tr`] for a text that never changes;
//! - [`say!`](crate::say) for a text with values in it, each one with its name: `{name}`;
//! - [`say_n!`](crate::say_n) for a text that depends on a number of things;
//! - [`tr_in`] for a short text that another language says in different ways in different places.
//!
//! These calls need the text itself, and not a variable, because the script `po/update.sh` finds the texts by reading the code.
//!
//! The library speaks English until [`start`] is called, so the tests see the same texts on every machine.

use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::OnceLock;

/// The languages that have a catalogue: the code of the language, and its catalogue.
/// English is not here, because it is the language of the code.
const CATALOGUES: [(&str, &str); 1] = [("fr", include_str!("../po/fr.po"))];

/// The code of the language of the texts in the code.
pub const ENGLISH: &str = "en";

/// The catalogue that the studio uses, or nothing for English.
static CHOSEN: OnceLock<Option<Catalogue>> = OnceLock::new();

/// Returns the codes of all the languages that the studio speaks.
pub fn all() -> impl Iterator<Item = &'static str> {
    std::iter::once(ENGLISH).chain(CATALOGUES.iter().map(|(code, _)| *code))
}

/// Returns the code of the language that `given` asks for, if the studio speaks this language.
/// `given` is a code such as `fr`, or the name of a locale such as `fr_FR.UTF-8`.
pub fn known(given: &str) -> Option<&'static str> {
    let end = given.find(['_', '-', '.', '@']).unwrap_or(given.len());
    all().find(|code| code.eq_ignore_ascii_case(&given[..end]))
}

/// Returns the language that the system asks for, where `variable` gives the variables of the environment.
/// The variables are read in the same way as every program that uses gettext reads them.
pub fn of_the_system(variable: impl Fn(&str) -> Option<String>) -> &'static str {
    let locale = ["LC_ALL", "LC_MESSAGES", "LANG"]
        .into_iter()
        .filter_map(&variable)
        .find(|locale| !locale.is_empty())
        .unwrap_or_default();
    if locale.is_empty() || ["C", "POSIX"].contains(&locale.split('.').next().unwrap_or("")) {
        return ENGLISH;
    }
    // This variable is a list of languages, and the first one that the studio speaks is the good one.
    let wished = variable("LANGUAGE").filter(|wished| !wished.is_empty());
    let wished = wished.unwrap_or(locale);
    wished.split(':').find_map(known).unwrap_or(ENGLISH)
}

/// Makes the studio speak the language with this code, until the end of the program.
/// Only the first call does something.
pub fn start(code: &str) {
    let catalogue = CATALOGUES.iter().find(|(of, _)| *of == code);
    let _ = CHOSEN.set(catalogue.map(|(_, written)| Catalogue::read(written)));
}

#[cfg(test)]
thread_local! {
    /// The catalogue that one test uses, and that the other tests do not see.
    static HERE: std::cell::Cell<Option<&'static Catalogue>> = const { std::cell::Cell::new(None) };
}

/// Calls `test` with the studio speaking the language with this code, on this thread only.
#[cfg(test)]
pub(crate) fn speaking<T>(code: &str, test: impl FnOnce() -> T) -> T {
    /// Goes back to English, also when the test fails.
    struct Back;
    impl Drop for Back {
        fn drop(&mut self) {
            HERE.set(None);
        }
    }
    let (_, written) = CATALOGUES.iter().find(|(of, _)| *of == code).unwrap();
    HERE.set(Some(Box::leak(Box::new(Catalogue::read(written)))));
    let _back = Back;
    test()
}

/// Returns the catalogue in use, or nothing for English.
fn chosen() -> Option<&'static Catalogue> {
    #[cfg(test)]
    if let Some(here) = HERE.get() {
        return Some(here);
    }
    CHOSEN.get()?.as_ref()
}

/// Returns `text` in the language of the studio.
pub fn tr(text: &'static str) -> &'static str {
    chosen()
        .and_then(|catalogue| catalogue.one(text))
        .unwrap_or(text)
}

/// Returns `text` in the language of the studio, as this language says it in this `context`.
/// The context is only for the translators, and it is never shown.
pub fn tr_in(context: &'static str, text: &'static str) -> &'static str {
    chosen()
        .and_then(|catalogue| catalogue.one(&key(Some(context), text)))
        .unwrap_or(text)
}

/// Returns the form of a text that goes with `count` things.
/// `one` is the English text for one thing, and `several` is the English text for every other number.
pub fn tr_n(one: &'static str, several: &'static str, count: u64) -> &'static str {
    chosen()
        .and_then(|catalogue| catalogue.counted(one, count))
        .unwrap_or(if count == 1 { one } else { several })
}

/// Returns `number`, which was written with a point, with the decimal mark of the language.
pub fn decimal(number: String) -> String {
    // Translators: this is the mark between the whole part of a number and its decimals.
    let mark = tr_in("decimal mark", ".");
    if mark == "." {
        number
    } else {
        number.replace('.', mark)
    }
}

/// Returns a text in the language of the studio, with values in it.
/// Each `{name}` of the text is replaced by the value that is given for this name: `name = value`, or only `name` for a variable with this name.
/// `{name:.2}` writes a number with two decimals, and `{name:02}` writes a whole number with at least two digits.
#[macro_export]
macro_rules! say {
    (@value $name:ident) => {
        $crate::language::Said::said(&$name)
    };
    (@value $name:ident = $value:expr) => {
        $crate::language::Said::said(&$value)
    };
    ($text:literal $(, $name:ident $(= $value:expr)?)* $(,)?) => {
        $crate::language::filled(
            $crate::language::tr($text),
            &[$((stringify!($name), $crate::say!(@value $name $(= $value)?))),*],
        )
    };
}

/// Returns a text that depends on a number of things, in the language of the studio.
/// The first text is for one thing, and the second text is for every other number.
/// The first value is this number, and the other values are as in [`say!`](crate::say).
#[macro_export]
macro_rules! say_n {
    ($one:literal, $several:literal, $count_name:ident = $count:expr
     $(, $name:ident $(= $value:expr)?)* $(,)?) => {{
        let count = $count as u64;
        $crate::language::filled(
            $crate::language::tr_n($one, $several, count),
            &[
                (stringify!($count_name), $crate::language::Said::said(&count)),
                $((stringify!($name), $crate::say!(@value $name $(= $value)?))),*
            ],
        )
    }};
}

/// A value to write in a text.
#[derive(Debug, Clone)]
pub enum Value<'a> {
    /// A text, which is written as it is.
    Text(&'a str),
    /// A whole number.
    Whole(u64),
    /// A number, and how it is written when the text does not say how many decimals it wants.
    Number(f64, String),
}

/// What can be written in a text of the studio.
pub trait Said {
    /// Returns this value, ready to be written.
    fn said(&self) -> Value<'_>;
}

impl<T: Said + ?Sized> Said for &T {
    fn said(&self) -> Value<'_> {
        (**self).said()
    }
}

impl Said for str {
    fn said(&self) -> Value<'_> {
        Value::Text(self)
    }
}

impl Said for String {
    fn said(&self) -> Value<'_> {
        Value::Text(self)
    }
}

impl Said for Cow<'_, str> {
    fn said(&self) -> Value<'_> {
        Value::Text(self)
    }
}

impl Said for u64 {
    fn said(&self) -> Value<'_> {
        Value::Whole(*self)
    }
}

impl Said for u32 {
    fn said(&self) -> Value<'_> {
        Value::Whole((*self).into())
    }
}

impl Said for usize {
    fn said(&self) -> Value<'_> {
        Value::Whole(*self as u64)
    }
}

impl Said for f32 {
    fn said(&self) -> Value<'_> {
        Value::Number((*self).into(), self.to_string())
    }
}

impl Said for f64 {
    fn said(&self) -> Value<'_> {
        Value::Number(*self, self.to_string())
    }
}

impl Value<'_> {
    /// Returns the value as it is written in a text that asks for it with `how`: what comes after the `:`.
    fn written(&self, how: &str) -> String {
        match self {
            Value::Text(text) => (*text).to_owned(),
            Value::Whole(number) => {
                let digits = how.parse().unwrap_or(0);
                format!("{number:0digits$}")
            }
            Value::Number(number, short) => {
                let decimals = how.strip_prefix('.').and_then(|how| how.parse().ok());
                decimal(match decimals {
                    Some(decimals) => format!("{number:.*}", decimals),
                    None => short.clone(),
                })
            }
        }
    }
}

/// Returns `text` with each `{name}` replaced by the value of this name.
/// A name that has no value stays as it is written, so that nothing is lost when a catalogue has a mistake.
pub fn filled(text: &str, values: &[(&str, Value<'_>)]) -> String {
    let mut out = String::with_capacity(text.len() + 16 * values.len());
    let mut rest = text;
    while let Some((before, asked, after)) = next_name(rest) {
        out.push_str(before);
        let (name, how) = asked.split_once(':').unwrap_or((asked, ""));
        match values.iter().find(|(of, _)| *of == name) {
            Some((_, value)) => out.push_str(&value.written(how)),
            None => {
                out.push('{');
                out.push_str(asked);
                out.push('}');
            }
        }
        rest = after;
    }
    out.push_str(rest);
    out
}

/// Returns the next `{name}` of `text`: what is before it, what is between its braces, and what is after it.
fn next_name(text: &str) -> Option<(&str, &str, &str)> {
    let start = text.find('{')?;
    let end = start + text[start..].find('}')?;
    Some((&text[..start], &text[start + 1..end], &text[end + 1..]))
}

/// Returns the key of a text in a catalogue.
/// The context and the text are put together with the mark that gettext uses, and no text has this mark in it.
fn key(context: Option<&str>, text: &str) -> String {
    match context {
        Some(context) => format!("{context}\u{4}{text}"),
        None => text.to_owned(),
    }
}

/// The translations of the texts into one language.
#[derive(Debug, Default)]
struct Catalogue {
    /// The translation of each text: one form, or one form for each plural form of the language.
    texts: HashMap<String, Vec<String>>,
    /// How the language chooses a plural form.
    plural: Plural,
}

/// One entry of a `.po` file.
#[derive(Debug, Default)]
struct Written {
    context: Option<String>,
    text: Option<String>,
    several: Option<String>,
    forms: Vec<String>,
    /// Tells whether the entry is marked as a translation that a person must check.
    fuzzy: bool,
}

/// Returns the entries of a `.po` file, with its header, which is the entry of the empty text.
fn entries(written: &str) -> Vec<Written> {
    /// The part of the entry that a line without a keyword continues.
    enum Part {
        Context,
        Text,
        Several,
        Form,
    }
    let mut all = Vec::new();
    let mut entry = Written::default();
    let mut part = Part::Text;
    for line in written.lines().map(str::trim) {
        // An entry ends where the next entry starts: at its first comment, at its context or at its text.
        let starts =
            line.starts_with('#') || line.starts_with("msgctxt ") || line.starts_with("msgid ");
        if starts && !entry.forms.is_empty() {
            all.push(std::mem::take(&mut entry));
            part = Part::Text;
        }
        if let Some(flags) = line.strip_prefix("#,") {
            entry.fuzzy |= flags.split(',').any(|flag| flag.trim() == "fuzzy");
        }
        if line.starts_with('#') {
            continue;
        }
        let Some(quote) = line.find('"') else {
            continue;
        };
        let said = unquoted(&line[quote..]);
        match line[..quote].trim() {
            "msgctxt" => {
                entry.context = Some(said);
                part = Part::Context;
            }
            "msgid" => {
                entry.text = Some(said);
                part = Part::Text;
            }
            "msgid_plural" => {
                entry.several = Some(said);
                part = Part::Several;
            }
            keyword if keyword.starts_with("msgstr") => {
                entry.forms.push(said);
                part = Part::Form;
            }
            _ => {
                let whole = match part {
                    Part::Context => entry.context.as_mut(),
                    Part::Text => entry.text.as_mut(),
                    Part::Several => entry.several.as_mut(),
                    Part::Form => entry.forms.last_mut(),
                };
                if let Some(whole) = whole {
                    whole.push_str(&said);
                }
            }
        }
    }
    if !entry.forms.is_empty() {
        all.push(entry);
    }
    all
}

/// Returns the text that is written between quotes in a `.po` file.
fn unquoted(quoted: &str) -> String {
    let inside = quoted.strip_prefix('"').unwrap_or(quoted);
    let inside = inside.strip_suffix('"').unwrap_or(inside);
    let mut out = String::with_capacity(inside.len());
    let mut letters = inside.chars();
    while let Some(letter) = letters.next() {
        match letter {
            '\\' => match letters.next() {
                Some('n') => out.push('\n'),
                Some('t') => out.push('\t'),
                Some(other) => out.push(other),
                None => {}
            },
            other => out.push(other),
        }
    }
    out
}

impl Catalogue {
    /// Reads a catalogue from what a `.po` file says.
    /// A translation that is empty, or that a person must check, is left out.
    fn read(written: &str) -> Self {
        let mut catalogue = Catalogue::default();
        for entry in entries(written) {
            let Some(text) = entry.text else { continue };
            if text.is_empty() {
                let rule = entry.forms.first().and_then(|header| {
                    let line = header
                        .lines()
                        .find(|line| line.starts_with("Plural-Forms:"))?;
                    Plural::read(line)
                });
                catalogue.plural = rule.unwrap_or_default();
            } else if !entry.fuzzy && entry.forms.iter().all(|form| !form.is_empty()) {
                let key = key(entry.context.as_deref(), &text);
                catalogue.texts.insert(key, entry.forms);
            }
        }
        catalogue
    }

    /// Returns the translation of the text with this key.
    fn one(&self, key: &str) -> Option<&str> {
        Some(self.texts.get(key)?.first()?)
    }

    /// Returns the translation of the text with this key that goes with `count` things.
    fn counted(&self, key: &str, count: u64) -> Option<&str> {
        let forms = self.texts.get(key)?;
        Some(forms.get(self.plural.form(count))?)
    }
}

/// The rule that chooses the plural form for a number of things.
/// A `.po` file writes this rule as an expression of the language C, where `n` is the number.
#[derive(Debug, Clone, PartialEq)]
struct Plural(Vec<Sign>);

/// One sign of such an expression.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Sign {
    /// The number of things.
    Count,
    /// A number that is written in the rule.
    Number(u64),
    /// An operator or a parenthesis.
    Mark(&'static str),
}

/// The marks of an expression, where a mark comes before each mark that is its start.
const MARKS: [&str; 15] = [
    "||", "&&", "==", "!=", "<=", ">=", "<", ">", "%", "?", ":", "(", ")", "+", "-",
];

/// The operators with two sides, from the ones that are computed last to the ones that are computed first.
const OPERATORS: [&[&str]; 6] = [
    &["||"],
    &["&&"],
    &["==", "!="],
    &["<=", ">=", "<", ">"],
    &["+", "-"],
    &["%"],
];

impl Default for Plural {
    /// The rule of English: one form for one thing, and one form for every other number.
    fn default() -> Self {
        Plural(vec![Sign::Count, Sign::Mark("!="), Sign::Number(1)])
    }
}

impl Plural {
    /// Reads the rule from the line `Plural-Forms` of a header, if the line has a rule that can be computed.
    fn read(line: &str) -> Option<Self> {
        let (_, rule) = line.split_once("plural=")?;
        // (`nplurals=2` comes first on the line, but it is not found here, because it has an `s` before its sign.)
        let mut rest = rule.trim().trim_end_matches(';').trim_end();
        let mut signs = Vec::new();
        while let Some(first) = rest.chars().next() {
            let digits = rest.len() - rest.trim_start_matches(|c: char| c.is_ascii_digit()).len();
            let length = if first.is_whitespace() {
                first.len_utf8()
            } else if first == 'n' {
                signs.push(Sign::Count);
                1
            } else if digits > 0 {
                signs.push(Sign::Number(rest[..digits].parse().ok()?));
                digits
            } else {
                let mark = MARKS.into_iter().find(|mark| rest.starts_with(mark))?;
                signs.push(Sign::Mark(mark));
                mark.len()
            };
            rest = &rest[length..];
        }
        let rule = Plural(signs);
        rule.computed(1).map(|_| rule)
    }

    /// Returns the place of the form that goes with `count` things.
    fn form(&self, count: u64) -> usize {
        self.computed(count).unwrap_or(0) as usize
    }

    /// Returns the value of the whole expression, or nothing if it is not a correct expression.
    fn computed(&self, count: u64) -> Option<u64> {
        let mut signs = self.0.as_slice();
        let value = choice(&mut signs, count)?;
        signs.is_empty().then_some(value)
    }
}

/// Takes `mark` from the start of `signs`, and tells whether it was there.
fn takes(signs: &mut &[Sign], mark: &str) -> bool {
    match signs {
        [Sign::Mark(first), rest @ ..] if *first == mark => {
            *signs = rest;
            true
        }
        _ => false,
    }
}

/// Computes `a ? b : c`, or an expression without a question.
fn choice(signs: &mut &[Sign], count: u64) -> Option<u64> {
    let asked = sides(signs, count, 0)?;
    if !takes(signs, "?") {
        return Some(asked);
    }
    let yes = choice(signs, count)?;
    if !takes(signs, ":") {
        return None;
    }
    let no = choice(signs, count)?;
    Some(if asked != 0 { yes } else { no })
}

/// Computes an expression with the operators of `OPERATORS` from this `level` on.
fn sides(signs: &mut &[Sign], count: u64, level: usize) -> Option<u64> {
    let Some(operators) = OPERATORS.get(level) else {
        return value(signs, count);
    };
    let mut left = sides(signs, count, level + 1)?;
    while let Some(operator) = operators.iter().find(|mark| takes(signs, mark)) {
        let right = sides(signs, count, level + 1)?;
        left = match *operator {
            "||" => u64::from(left != 0 || right != 0),
            "&&" => u64::from(left != 0 && right != 0),
            "==" => u64::from(left == right),
            "!=" => u64::from(left != right),
            "<=" => u64::from(left <= right),
            ">=" => u64::from(left >= right),
            "<" => u64::from(left < right),
            ">" => u64::from(left > right),
            "+" => left.checked_add(right)?,
            "-" => left.checked_sub(right)?,
            _ => left.checked_rem(right)?,
        };
    }
    Some(left)
}

/// Takes a number, the number of things, or an expression between parentheses.
fn value(signs: &mut &[Sign], count: u64) -> Option<u64> {
    if takes(signs, "(") {
        let inside = choice(signs, count)?;
        return takes(signs, ")").then_some(inside);
    }
    let (first, rest) = signs.split_first()?;
    let value = match first {
        Sign::Count => count,
        Sign::Number(number) => *number,
        Sign::Mark(_) => return None,
    };
    *signs = rest;
    Some(value)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;
    use std::path::Path;

    /// Takes the text between quotes that `code` starts with, after spaces, and returns the text and what comes after it.
    fn literal(code: &str) -> Option<(String, &str)> {
        let inside = code.trim_start().strip_prefix('"')?;
        let mut out = String::new();
        let mut rest = inside;
        loop {
            let letter = rest.chars().next()?;
            rest = &rest[letter.len_utf8()..];
            match letter {
                '"' => return Some((out, rest)),
                '\\' => {
                    let escaped = rest.chars().next()?;
                    rest = &rest[escaped.len_utf8()..];
                    match escaped {
                        'n' => out.push('\n'),
                        'u' => {
                            let end = rest.find('}')?;
                            let number = u32::from_str_radix(&rest[1..end], 16).ok()?;
                            out.push(char::from_u32(number)?);
                            rest = &rest[end + 1..];
                        }
                        // The end of the line and the spaces after it are not in the text.
                        '\n' => rest = rest.trim_start(),
                        other => out.push(other),
                    }
                }
                other => out.push(other),
            }
        }
    }

    /// The code of each file, without its tests and without its comments.
    fn code_of_all_files() -> Vec<String> {
        let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let files = std::fs::read_dir(folder).unwrap();
        files
            .map(|file| {
                let code = std::fs::read_to_string(file.unwrap().path()).unwrap();
                let code = code.split("#[cfg(test)]\nmod tests").next().unwrap();
                let lines = code
                    .lines()
                    .filter(|line| !line.trim_start().starts_with("//"));
                lines.collect::<Vec<_>>().join("\n")
            })
            .collect()
    }

    /// The texts of the whole code that are shown in the language of the studio: the key of each text, and its form for several things.
    fn texts_of_the_code() -> BTreeMap<String, Option<String>> {
        let mut texts = BTreeMap::new();
        for code in code_of_all_files() {
            for (call, parts) in [("tr(", 1), ("say!(", 1), ("say_n!(", 2), ("tr_in(", 2)] {
                for (at, _) in code.match_indices(call) {
                    let before = code[..at].chars().next_back();
                    if before.is_some_and(|c| c.is_alphanumeric() || c == '_') {
                        continue;
                    }
                    let Some((first, rest)) = literal(&code[at + call.len()..]) else {
                        continue;
                    };
                    let second = (parts == 2).then(|| {
                        let rest = rest.trim_start().strip_prefix(',').unwrap();
                        literal(rest).unwrap().0
                    });
                    match call {
                        "tr_in(" => texts.insert(key(Some(&first), &second.unwrap()), None),
                        _ => texts.insert(first, second),
                    };
                }
            }
        }
        texts
    }

    /// The names between braces in a text, with the way each one is written, in alphabetical order.
    fn names(text: &str) -> Vec<&str> {
        let mut names = Vec::new();
        let mut rest = text;
        while let Some((_, name, after)) = next_name(rest) {
            names.push(name);
            rest = after;
        }
        names.sort_unstable();
        names.dedup();
        names
    }

    #[test]
    fn each_catalogue_has_every_text_of_the_code_and_no_other_text() {
        let texts = texts_of_the_code();
        assert!(texts.len() > 450, "{}", texts.len());
        for (code, written) in CATALOGUES {
            let catalogue = Catalogue::read(written);
            for (text, several) in &texts {
                let forms = catalogue.texts.get(text);
                let forms = forms.unwrap_or_else(|| {
                    panic!("{code}: this text has no translation, run po/update.sh: {text:?}")
                });
                // A translation uses the same values, written in the same way.
                // Only the form for one thing can leave out the number.
                let wanted = names(several.as_ref().unwrap_or(text));
                assert_eq!(names(forms.last().unwrap()), wanted, "{code}: {text:?}");
                for form in forms {
                    let known = names(form).iter().all(|name| wanted.contains(name));
                    assert!(known, "{code}: {form:?}");
                }
                // A text with several forms has all the forms that the rule of the language can ask for.
                let most = (0..200).map(|count| catalogue.plural.form(count)).max();
                let wanted = several.as_ref().map_or(1, |_| most.unwrap() + 1);
                assert_eq!(forms.len(), wanted, "{code}: {text:?}");
            }
            for text in catalogue.texts.keys() {
                let known = texts.contains_key(text);
                assert!(known, "{code}: the code does not have this text: {text:?}");
            }
        }
    }

    /// Returns every text between quotes of `code`, which has no comment in it.
    fn literals(code: &str) -> Vec<String> {
        let mut found = Vec::new();
        let mut rest = code;
        while let Some(at) = rest.find(['"', '\'']) {
            let here = &rest[at..];
            rest = if here.starts_with('"') {
                let (text, after) = literal(here).unwrap();
                found.push(text);
                after
            } else if here.starts_with("'\\") {
                // A letter such as '\n' or '\''.
                let end = here[3..].find('\'').unwrap();
                &here[3 + end + 1..]
            } else {
                // A letter such as '"', or the name of a lifetime.
                let mut letters = here[1..].chars();
                let letter = letters.next().unwrap();
                match letters.next() {
                    Some('\'') => &here[1 + letter.len_utf8() + 1..],
                    _ => &here[1..],
                }
            };
        }
        found
    }

    /// A text that is written in the code without a call to this module stays in English in every language.
    #[test]
    fn no_text_of_the_code_is_forgotten() {
        let texts = texts_of_the_code();
        let known: Vec<&str> = texts
            .iter()
            .flat_map(|(text, several)| {
                let text = text.split('\u{4}').next_back().unwrap();
                [text, several.as_deref().unwrap_or(text)]
            })
            .collect();
        let mut forgotten = Vec::new();
        for code in code_of_all_files() {
            for text in literals(&code) {
                // Two words of small letters, one after the other, are something to read.
                let word =
                    |word: &&str| word.len() > 1 && word.chars().all(|c| c.is_ascii_lowercase());
                let words: Vec<&str> = text.split(' ').collect();
                let readable = words.windows(2).any(|two| two.iter().all(word));
                if readable && !known.contains(&text.as_str()) {
                    forgotten.push(text);
                }
            }
        }
        // These ones are for the people who read the code, and for the translators.
        forgotten.sort_unstable();
        assert_eq!(forgotten, ["a free name always exists", "decimal mark"]);
    }

    #[test]
    fn a_text_is_said_in_the_language_of_the_studio() {
        // (This text has a name, so that `po/update.sh` does not find it.)
        const NOWHERE: &str = "a text that no catalogue has";
        let said = || {
            [
                tr("Save").to_owned(),
                tr(NOWHERE).to_owned(),
                tr_in("priority", "high").to_owned(),
                tr("high pass").to_owned(),
                say!("Bus {name}", name = "world"),
                say!("{size:.1} kB", size = 1.25_f32),
                say!("gain {gain}", gain = 0.5_f32),
                say_n!("{n} event", "{n} events", n = 0_usize),
                say_n!("{n} event", "{n} events", n = 1_usize),
                say_n!("{n} event", "{n} events", n = 2_usize),
                decimal("-3.5 dB".to_owned()),
            ]
        };
        assert_eq!(
            said(),
            [
                "Save",
                NOWHERE,
                "high",
                "high pass",
                "Bus world",
                "1.2 kB",
                "gain 0.5",
                "0 events",
                "1 event",
                "2 events",
                "-3.5 dB"
            ]
        );
        assert_eq!(
            speaking("fr", said),
            [
                "Enregistrer",
                NOWHERE,
                "haute",
                "passe-haut",
                "Bus world",
                "1,2\u{a0}ko",
                "gain 0,5",
                "0 événement",
                "1 événement",
                "2 événements",
                "-3,5 dB"
            ]
        );
        // The language of one test is not the language of the next one.
        assert_eq!(tr("Save"), "Save");
    }

    #[test]
    fn the_values_of_a_text_are_put_at_the_place_of_their_names() {
        let (name, count, size) = ("a {b}".to_owned(), 7_u32, 2.0 / 3.0);
        let fill = |text: &str| {
            let values = [
                ("name", name.said()),
                ("count", count.said()),
                ("size", size.said()),
            ];
            filled(text, &values)
        };
        // The order is free, a value can come many times, and a value that looks like a name is not filled again.
        assert_eq!(fill("{count}: {name}, {name}"), "7: a {b}, a {b}");
        assert_eq!(fill("{count:03} {size:.2} {size:.0}"), "007 0.67 1");
        assert_eq!(fill("{other} {other:.1} {name"), "{other} {other:.1} {name");
        assert_eq!(fill(""), "");
    }

    #[test]
    fn the_language_of_the_system_is_read_as_other_programs_read_it() {
        let language = |set: &[(&str, &str)]| {
            of_the_system(|asked| {
                let found = set.iter().find(|(name, _)| *name == asked);
                found.map(|(_, value)| (*value).to_owned())
            })
        };
        assert_eq!(language(&[]), "en");
        assert_eq!(language(&[("LANG", "fr_FR.UTF-8")]), "fr");
        assert_eq!(language(&[("LANG", "fr_CA@euro")]), "fr");
        assert_eq!(language(&[("LANG", "fr")]), "fr");
        assert_eq!(language(&[("LANG", "frp_IT.UTF-8")]), "en");
        assert_eq!(language(&[("LANG", "de_DE.UTF-8")]), "en");
        // The first of these variables that says something is the good one.
        let (french, english) = ("fr_FR.UTF-8", "en_GB.UTF-8");
        assert_eq!(language(&[("LANG", french), ("LC_ALL", english)]), "en");
        assert_eq!(language(&[("LANG", french), ("LC_ALL", "")]), "fr");
        let messages = ("LC_MESSAGES", french);
        assert_eq!(language(&[("LANG", english), messages]), "fr");
        // The list of languages comes before them, except when the system asks for no language at all.
        let list = ("LANGUAGE", "de:fr:en");
        assert_eq!(language(&[("LANG", english), list]), "fr");
        assert_eq!(language(&[("LANG", "C.UTF-8"), list]), "en");
        assert_eq!(language(&[("LANG", "POSIX"), list]), "en");
        assert_eq!(language(&[("LANG", french), ("LANGUAGE", "de")]), "en");
        assert_eq!(language(&[("LANG", french), ("LANGUAGE", "")]), "fr");
    }

    #[test]
    fn a_catalogue_is_read_as_translators_write_it() {
        let written = r#"
# A comment.
msgid ""
msgstr ""
"Language: xx\n"
"Plural-Forms: nplurals=3; plural=(n%10==1 && n%100!=11 ? 0 : n%10>=2 && n"
"%10<=4 && (n%100<10 || n%100>=20) ? 1 : 2);\n"

#: src/ui.rs
msgid "one"
msgstr "a \"quoted\" one\\"
msgid ""
"long "
"text\n"
msgstr ""
"two\n"
"lines"

msgctxt "place"
msgid "one"
msgstr "one here"

#, fuzzy, rust-format
msgid "to check"
msgstr "not this"

#, rust-format
msgid "not done"
msgstr ""

msgid "{n} thing"
msgid_plural "{n} things"
msgstr[0] "A{n}"
msgstr[1] "B{n}"
msgstr[2] "C{n}"

#~ msgid "gone"
#~ msgstr "not this"
"#;
        let catalogue = Catalogue::read(written);
        assert_eq!(catalogue.one("one"), Some("a \"quoted\" one\\"));
        assert_eq!(catalogue.one("long text\n"), Some("two\nlines"));
        assert_eq!(catalogue.one(&key(Some("place"), "one")), Some("one here"));
        for none in ["to check", "not done", "gone", ""] {
            assert_eq!(catalogue.one(none), None, "{none}");
        }
        assert_eq!(catalogue.texts.len(), 4);
        // This is the rule of Russian, which has three forms.
        let form = |count| catalogue.counted("{n} thing", count).unwrap();
        for (count, wanted) in [(1, 'A'), (21, 'A'), (3, 'B'), (24, 'B')] {
            assert!(form(count).starts_with(wanted), "{count}");
        }
        for count in [0, 5, 11, 12, 14, 111, 113] {
            assert!(form(count).starts_with('C'), "{count}");
        }
    }

    #[test]
    fn the_rules_of_many_languages_can_be_computed() {
        let forms = |rule: &str| {
            let rule = Plural::read(&format!("Plural-Forms: nplurals=9; plural={rule};"));
            rule.map(|rule| [0, 1, 2, 3, 11, 101].map(|count| rule.form(count)))
        };
        assert_eq!(forms("0"), Some([0; 6]));
        assert_eq!(forms("n != 1"), Some([1, 0, 1, 1, 1, 1]));
        assert_eq!(forms("(n > 1)"), Some([0, 0, 1, 1, 1, 1]));
        // Arabic has six forms.
        let arabic =
            "n==0 ? 0 : n==1 ? 1 : n==2 ? 2 : n%100>=3 && n%100<=10 ? 3 : n%100>=11 ? 4 : 5";
        assert_eq!(forms(arabic), Some([0, 1, 2, 3, 4, 5]));
        assert_eq!(forms("n - 1 < 2 || n + 1 == 4"), forms("n>0 && n<=3"));
        // A rule that is not correct is not used, and the catalogue then has the rule of English.
        for wrong in ["", "n >", "(n", "n ? 1", "n $ 2", "1 2", "n % 0", "x"] {
            assert_eq!(forms(wrong), None, "{wrong}");
        }
        assert_eq!(Plural::default().form(1), 0);
        assert_eq!(Plural::default().form(0), 1);
    }
}
