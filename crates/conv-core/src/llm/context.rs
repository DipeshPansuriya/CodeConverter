//! What a model is told about one function (PLAN-V2 section 5), in the same
//! shape for every source language. A converter fills it; the lines become
//! `Hole::context`. It takes names, types and signatures only, never a value
//! from the source.

use std::collections::BTreeSet;

/// The parts, in the order the model reads them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Part {
    /// A touched type and its fields under their output names.
    Fields,
    Constructor,
    Static,
    /// A property of the source that is a method in the output.
    Property,
    /// The exact name and signature of a function to call.
    Call,
    /// Crates, traits and error values that exist.
    Available,
    /// One way of writing each dependency.
    Usage,
}

impl Part {
    /// The word a line of this part starts with.
    pub const fn label(self) -> &'static str {
        match self {
            Part::Fields => "type",
            Part::Constructor => "constructor",
            Part::Static => "static",
            Part::Property => "property",
            Part::Call => "call",
            Part::Available => "available",
            Part::Usage => "usage",
        }
    }
}

#[derive(Debug, Default)]
pub struct FunctionContext {
    /// Lines that go first, as the converter wrote them (imports, notes).
    preamble: Vec<String>,
    lines: BTreeSet<(Part, String)>,
}

impl FunctionContext {
    pub fn new(preamble: Vec<String>) -> Self {
        Self {
            preamble,
            lines: BTreeSet::new(),
        }
    }

    /// Line breaks are taken out: one entry is one line, so no entry can pose
    /// as another, or as an import.
    pub fn add(&mut self, part: Part, text: &str) {
        let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
        self.lines.insert((part, text));
    }

    pub fn lines(self) -> Vec<String> {
        let parts = self
            .lines
            .into_iter()
            .map(|(part, text)| format!("{}: {text}", part.label()));
        self.preamble.into_iter().chain(parts).collect()
    }
}
