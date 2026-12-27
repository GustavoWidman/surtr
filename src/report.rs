//! What the loader leaves for the system that it starts, to find out how it came to be started.

use alloc::{
    string::{String, ToString},
    vec::Vec,
};

use crate::Why;

/// What became of the count of tries in the name of the entry's file.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Counted {
    /// The entry counts no tries, or its file is marked as one that isn't to be changed.
    #[default]
    No,
    /// The try was taken, and it's on the disk.
    Yes,
    /// The try could not be taken. The entry only started because someone asked for it.
    Failed,
}

impl Counted {
    fn as_str(self) -> &'static str {
        match self {
            Counted::No => "no",
            Counted::Yes => "yes",
            Counted::Failed => "failed",
        }
    }
}

/// How the entry that runs was found. It's in the EFI variable `SurtrReport`, whose vendor is
/// [`VENDOR`](Report::VENDOR), as UTF-16 text that ends with a zero.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Report {
    /// The id of the entry.
    pub entry: String,
    /// The setting that it was chosen by, or `None` if it's one this version doesn't know.
    pub why: Option<Why>,
    /// Whether the try was counted.
    pub counted: Counted,
    /// The entries that should have been started before this one, and why each wasn't.
    pub skipped: Vec<(String, String)>,
}

impl Report {
    /// The vendor of the variable.
    pub const VENDOR: &str = "29643a5a-0699-403d-9462-1faa6d78862d";

    /// Reads the text of the variable. Lines that it doesn't know change nothing.
    pub fn parse(text: &str) -> Report {
        let mut report = Report::default();
        for (name, value) in text.lines().filter_map(|line| line.split_once('=')) {
            match name {
                "entry" => report.entry = value.to_string(),
                "why" => report.why = Why::ALL.into_iter().find(|why| why.as_str() == value),
                "counted" => {
                    let all = [Counted::No, Counted::Yes, Counted::Failed];
                    let found = all.into_iter().find(|counted| counted.as_str() == value);
                    report.counted = found.unwrap_or_default();
                }
                "skipped" => {
                    let (entry, reason) = value.split_once(' ').unwrap_or((value, ""));
                    report.skipped.push((entry.to_string(), reason.to_string()));
                }
                _ => {}
            }
        }
        report
    }
}

impl core::fmt::Display for Report {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        writeln!(f, "entry={}", self.entry)?;
        if let Some(why) = self.why {
            writeln!(f, "why={}", why.as_str())?;
        }
        writeln!(f, "counted={}", self.counted.as_str())?;
        for (entry, reason) in &self.skipped {
            writeln!(f, "skipped={entry} {reason}")?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn says_the_same_once_read() {
        let report = Report {
            entry: "nixos-41.conf".into(),
            why: Some(Why::First),
            counted: Counted::Yes,
            skipped: alloc::vec![("nixos-42.conf".into(), "the try could not be written".into())],
        };
        let text = report.to_string();
        assert_eq!(
            text,
            "entry=nixos-41.conf\nwhy=first\ncounted=yes\n\
             skipped=nixos-42.conf the try could not be written\n"
        );
        assert_eq!(Report::parse(&text), report);
        assert_eq!(Report::parse("why=stars\nmood=good\n"), Report::default());
    }
}
