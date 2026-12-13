//! A source file's outline: its functions and types, and the lines each
//! spans.
//!
//! A model that wants one function of a long file doesn't need the file:
//! the outline costs a line for each declaration, and tells it which lines
//! to read. [`of`] reads Rust, Python, JavaScript, TypeScript, Go, Swift,
//! C, C++ and Java with the grammars their editors use, so nesting,
//! strings and comments are followed as the language has them.
//!
//! What's listed is what a file declares at its top and inside its types,
//! modules and namespaces: functions and methods, types, and in Rust
//! constants. The insides of functions aren't looked at. Each line is the
//! declaration up to its body, after the lines it spans and a tab, indented
//! by how deep it sits. The lines start at the comments written right above
//! the declaration, so reading them brings its documentation along. What
//! the file imports comes first, on one line.
//!
//! # Queries
//!
//! Each language says what it declares in a tree-sitter query, with the
//! capture names tree-sitter's own tag queries use:
//!
//! - `@definition.<kind>` on a declaration. The kinds `class`,
//!   `interface`, `trait`, `impl`, `module` and `namespace` hold
//!   declarations of their own, which are listed under them.
//! - `@name` on its name, shown when the declaration's first line doesn't.
//! - `@doc` on a comment, or anything else written above a declaration
//!   that belongs to it.
//! - `@import` on an import, with `@path` on what it imports.
//!
//! A pattern with `(#set! long)` lists only declarations longer than a
//! line: variables, of which only those holding a function or a table
//! matter. One with `(#set! whole)` shows its declarations whole, where
//! the rest shows them up to their bodies: a function declared without
//! one, whose parameters run over several lines. One with `(#set! hidden)`
//! lists nothing, and keeps what is inside from being listed.

// Rust guideline compliant 2026-10-09

use std::collections::HashMap;
use std::fmt::Write as _;
use std::path::Path;
use std::sync::OnceLock;

use tree_sitter::{Language, Node, Parser, Query, QueryCursor, StreamingIterator as _};

/// The largest file outlined, in bytes: past any source file written by
/// hand, and quick to read.
pub(super) const MAX_BYTES: u64 = 2 * 1024 * 1024;
/// The most declarations listed.
const MAX_LISTED: usize = 500;
/// The longest a declaration is shown.
const MAX_SHOWN: usize = 160;
/// How deep declarations inside declarations are followed.
const MAX_DEPTH: usize = 4;
/// How far below the file's top, or below a declaration that holds
/// others, a declaration is looked for: through an `export`, a decorator,
/// a block. Deeper ones are inside something that isn't a declaration, and
/// the tree isn't searched there at all.
const REACH: u32 = 5;

/// The languages outlined, for the message that says so.
pub(super) const LANGUAGES: &str =
    "Rust, Python, JavaScript, TypeScript, Go, Swift, C, C++ and Java";

/// The kinds of declaration that hold declarations of their own.
const HOLDERS: [&str; 6] = ["class", "interface", "trait", "impl", "module", "namespace"];

/// Rust's declarations.
const RUST: &str = r"
[(line_comment) (block_comment) (attribute_item)] @doc
(use_declaration argument: (_) @path) @import
(function_item name: (_) @name) @definition.function
(function_signature_item name: (_) @name) @definition.function
(struct_item name: (_) @name) @definition.type
(enum_item name: (_) @name) @definition.type
(union_item name: (_) @name) @definition.type
(type_item name: (_) @name) @definition.type
(trait_item name: (_) @name) @definition.trait
(impl_item type: (_) @name) @definition.impl
(mod_item name: (_) @name) @definition.module
(const_item name: (_) @name) @definition.constant
(static_item name: (_) @name) @definition.constant
(macro_definition name: (_) @name) @definition.macro
";

/// Python's.
const PYTHON: &str = r"
[(comment) (decorator)] @doc
(import_statement name: (_) @path) @import
(import_from_statement module_name: (_) @path) @import
(function_definition name: (_) @name) @definition.function
(class_definition name: (_) @name) @definition.class
";

/// JavaScript's, and the part of TypeScript's they share.
const SCRIPT: &str = r"
(comment) @doc
(import_statement source: (_) @path) @import
(function_declaration name: (_) @name) @definition.function
(generator_function_declaration name: (_) @name) @definition.function
(class_declaration name: (_) @name) @definition.class
(method_definition name: (_) @name) @definition.method
((lexical_declaration) @definition.constant (#set! long))
((variable_declaration) @definition.constant (#set! long))
";

/// What TypeScript declares that JavaScript doesn't.
const TYPESCRIPT: &str = r"
(function_signature name: (_) @name) @definition.function
(abstract_class_declaration name: (_) @name) @definition.class
(method_signature name: (_) @name) @definition.method
(abstract_method_signature name: (_) @name) @definition.method
(interface_declaration name: (_) @name) @definition.interface
(type_alias_declaration name: (_) @name) @definition.type
(enum_declaration name: (_) @name) @definition.type
(internal_module name: (_) @name) @definition.namespace
(module name: (_) @name) @definition.namespace
";

/// Go's.
const GO: &str = r"
(comment) @doc
(import_spec path: (_) @path) @import
(function_declaration name: (_) @name) @definition.function
(method_declaration name: (_) @name) @definition.method
(type_spec name: (_) @name) @definition.type
(type_alias name: (_) @name) @definition.type
";

/// Swift's.
const SWIFT: &str = r"
[(comment) (multiline_comment)] @doc
(import_declaration) @import
(class_declaration name: (_) @name) @definition.class
(protocol_declaration name: (_) @name) @definition.interface
(function_declaration name: (_) @name) @definition.function
(protocol_function_declaration name: (_) @name) @definition.function
(init_declaration) @definition.function
(deinit_declaration) @definition.function
(subscript_declaration) @definition.function
(typealias_declaration name: (_) @name) @definition.type
";

/// C's, and the part of C++'s they share.
///
/// A declaration is listed when it declares a function, through the
/// pointers around its name; a variable isn't. `struct stat *` names a
/// type, and only `struct stat { … }` declares it. A type declared for
/// one variable, or one field of another type, is part of that.
const C: &str = r"
(comment) @doc
(preproc_include path: (_) @path) @import
(function_definition) @definition.function
((declaration declarator: [
  (function_declarator)
  (pointer_declarator declarator: (function_declarator))
  (pointer_declarator declarator: (pointer_declarator declarator: (function_declarator)))
  (parenthesized_declarator (function_declarator))
]) @definition.function (#set! whole))
((field_declaration declarator: [
  (function_declarator)
  (pointer_declarator declarator: (function_declarator))
  (pointer_declarator declarator: (pointer_declarator declarator: (function_declarator)))
  (parenthesized_declarator (function_declarator))
]) @definition.function (#set! whole))
((declaration) @definition.variable (#set! hidden))
((field_declaration) @definition.field (#set! hidden))
(struct_specifier name: (_)? @name body: (_)) @definition.class
(union_specifier name: (_)? @name body: (_)) @definition.type
(enum_specifier name: (_)? @name body: (_)) @definition.type
(type_definition declarator: (_) @name) @definition.type
";

/// What C++ declares that C doesn't.
const CPP: &str = r"
((declaration declarator: [
  (reference_declarator (function_declarator))
  (pointer_declarator declarator: (reference_declarator (function_declarator)))
]) @definition.function (#set! whole))
((field_declaration declarator: [
  (reference_declarator (function_declarator))
  (pointer_declarator declarator: (reference_declarator (function_declarator)))
]) @definition.function (#set! whole))
(class_specifier name: (_)? @name body: (_)) @definition.class
(namespace_definition) @definition.namespace
(alias_declaration name: (_) @name) @definition.type
(concept_definition name: (_) @name) @definition.type
";

/// Java's.
const JAVA: &str = r"
[(line_comment) (block_comment)] @doc
(import_declaration) @import
(class_declaration name: (_) @name) @definition.class
(interface_declaration name: (_) @name) @definition.interface
(enum_declaration name: (_) @name) @definition.class
(record_declaration name: (_) @name) @definition.class
(annotation_type_declaration name: (_) @name) @definition.interface
(method_declaration name: (_) @name) @definition.method
(constructor_declaration name: (_) @name) @definition.method
";

/// A language outlined.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Lang {
    Rust,
    Python,
    JavaScript,
    TypeScript,
    Tsx,
    Go,
    Swift,
    C,
    Cpp,
    Java,
}

impl Lang {
    /// Every language.
    #[cfg(test)]
    const ALL: [Self; 10] = [
        Self::Rust,
        Self::Python,
        Self::JavaScript,
        Self::TypeScript,
        Self::Tsx,
        Self::Go,
        Self::Swift,
        Self::C,
        Self::Cpp,
        Self::Java,
    ];

    /// The language of the file at `path`, by its extension.
    fn of(path: &Path) -> Option<Self> {
        let extension = path.extension()?.to_str()?.to_ascii_lowercase();
        Some(match extension.as_str() {
            "rs" => Self::Rust,
            "py" | "pyi" => Self::Python,
            "js" | "mjs" | "cjs" | "jsx" => Self::JavaScript,
            "ts" | "mts" | "cts" => Self::TypeScript,
            "tsx" => Self::Tsx,
            "go" => Self::Go,
            "swift" => Self::Swift,
            "c" => Self::C,
            // (A `.h` may be either; C++ reads both.)
            "h" | "cc" | "cpp" | "cxx" | "hh" | "hpp" | "hxx" => Self::Cpp,
            "java" => Self::Java,
            _ => return None,
        })
    }

    /// Its grammar.
    fn language(self) -> Language {
        match self {
            Self::Rust => tree_sitter_rust::LANGUAGE.into(),
            Self::Python => tree_sitter_python::LANGUAGE.into(),
            Self::JavaScript => tree_sitter_javascript::LANGUAGE.into(),
            Self::TypeScript => tree_sitter_typescript::LANGUAGE_TYPESCRIPT.into(),
            Self::Tsx => tree_sitter_typescript::LANGUAGE_TSX.into(),
            Self::Go => tree_sitter_go::LANGUAGE.into(),
            Self::Swift => tree_sitter_swift::LANGUAGE.into(),
            Self::C => tree_sitter_c::LANGUAGE.into(),
            Self::Cpp => tree_sitter_cpp::LANGUAGE.into(),
            Self::Java => tree_sitter_java::LANGUAGE.into(),
        }
    }

    /// The query that finds its declarations, in parts.
    fn query(self) -> [&'static str; 2] {
        match self {
            Self::Rust => [RUST, ""],
            Self::Python => [PYTHON, ""],
            Self::JavaScript => [SCRIPT, ""],
            Self::TypeScript | Self::Tsx => [SCRIPT, TYPESCRIPT],
            Self::Go => [GO, ""],
            Self::Swift => [SWIFT, ""],
            Self::C => [C, ""],
            Self::Cpp => [C, CPP],
            Self::Java => [JAVA, ""],
        }
    }

    /// Its grammar and query, made ready the first time a file in it is
    /// outlined and kept; `None` when its query doesn't fit its grammar.
    fn grammar(self) -> Option<&'static Grammar> {
        static RUST: OnceLock<Option<Grammar>> = OnceLock::new();
        static PYTHON: OnceLock<Option<Grammar>> = OnceLock::new();
        static JAVASCRIPT: OnceLock<Option<Grammar>> = OnceLock::new();
        static TYPESCRIPT: OnceLock<Option<Grammar>> = OnceLock::new();
        static TSX: OnceLock<Option<Grammar>> = OnceLock::new();
        static GO: OnceLock<Option<Grammar>> = OnceLock::new();
        static SWIFT: OnceLock<Option<Grammar>> = OnceLock::new();
        static C: OnceLock<Option<Grammar>> = OnceLock::new();
        static CPP: OnceLock<Option<Grammar>> = OnceLock::new();
        static JAVA: OnceLock<Option<Grammar>> = OnceLock::new();
        let kept = match self {
            Self::Rust => &RUST,
            Self::Python => &PYTHON,
            Self::JavaScript => &JAVASCRIPT,
            Self::TypeScript => &TYPESCRIPT,
            Self::Tsx => &TSX,
            Self::Go => &GO,
            Self::Swift => &SWIFT,
            Self::C => &C,
            Self::Cpp => &CPP,
            Self::Java => &JAVA,
        };
        kept.get_or_init(|| Grammar::new(self)).as_ref()
    }
}

/// What a capture of a query marks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Capture {
    /// A declaration; whether it holds declarations of its own.
    Definition { holds: bool },
    /// A declaration's name.
    Name,
    /// A comment, or something else written above a declaration.
    Doc,
    /// An import.
    Import,
    /// What an import imports.
    Path,
    /// Nothing the outline uses.
    Other,
}

/// A language ready to outline files in.
struct Grammar {
    language: Language,
    query: Query,
    /// What each of the query's captures marks, by the capture's number.
    captures: Vec<Capture>,
    /// How each of the query's patterns lists what it finds, by the
    /// pattern's number.
    patterns: Vec<Pattern>,
}

/// How a pattern of a query lists the declarations it finds.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Pattern {
    /// Only those longer than a line.
    long: bool,
    /// Whole, not up to their bodies.
    whole: bool,
    /// Not at all, and nothing inside them either.
    hidden: bool,
}

impl Grammar {
    /// `lang`'s; `None` when its query doesn't fit its grammar.
    fn new(lang: Lang) -> Option<Self> {
        let language = lang.language();
        let query = Query::new(&language, &lang.query().concat()).ok()?;
        let captures = query
            .capture_names()
            .iter()
            .map(|name| match *name {
                "name" => Capture::Name,
                "doc" => Capture::Doc,
                "import" => Capture::Import,
                "path" => Capture::Path,
                other => other
                    .strip_prefix("definition.")
                    .map_or(Capture::Other, |kind| Capture::Definition {
                        holds: HOLDERS.contains(&kind),
                    }),
            })
            .collect();
        let patterns = (0..query.pattern_count())
            .map(|pattern| {
                let set = |key: &str| {
                    query
                        .property_settings(pattern)
                        .iter()
                        .any(|set| &*set.key == key)
                };
                Pattern {
                    long: set("long"),
                    whole: set("whole"),
                    hidden: set("hidden"),
                }
            })
            .collect();
        Some(Self {
            language,
            query,
            captures,
            patterns,
        })
    }

    /// What capture number `index` marks.
    fn capture(&self, index: u32) -> Capture {
        usize::try_from(index)
            .ok()
            .and_then(|index| self.captures.get(index).copied())
            .unwrap_or(Capture::Other)
    }
}

/// Whether files named like `path` can be outlined.
pub(super) fn reads(path: &Path) -> bool {
    Lang::of(path).is_some()
}

/// The outline of `source`, the text of the file at `path`: a line for
/// each declaration; `None` when the language isn't one read here or the
/// file declares nothing.
pub(super) fn of(path: &Path, source: &str) -> Option<String> {
    let grammar = Lang::of(path)?.grammar()?;
    let mut parser = Parser::new();
    parser.set_language(&grammar.language).ok()?;
    // (A file with mistakes in it still has an outline: the grammar reads
    // around them.)
    let tree = parser.parse(source, None)?;
    let mut cursor = QueryCursor::new();
    cursor.set_max_start_depth(Some(REACH));
    let mut listing = Listing {
        grammar,
        source: source.as_bytes(),
        cursor,
        out: String::new(),
        listed: 0,
        more: 0,
    };
    let imports = listing.list(tree.root_node(), 0);
    if listing.listed == 0 {
        return None;
    }
    let mut out = imports.map(|imports| imports.line()).unwrap_or_default();
    out.push_str(&listing.out);
    if listing.more > 0 {
        let _ = writeln!(out, "({} more not listed)", listing.more);
    }
    Some(out)
}

/// A declaration found, with what the outline needs of it.
struct Declared<'tree> {
    node: Node<'tree>,
    name: Option<Node<'tree>>,
    /// Whether it holds declarations of its own.
    holds: bool,
    /// Whether it's shown whole, not up to its body.
    whole: bool,
    /// Whether it's listed: a variable on one line isn't, and nothing
    /// inside one that isn't is either.
    listed: bool,
}

/// What a file imports, and the lines its imports span.
struct Imports {
    first: usize,
    last: usize,
    paths: Vec<String>,
}

impl Imports {
    /// The outline's line for them.
    fn line(&self) -> String {
        let mut line = String::new();
        if self.first == self.last {
            let _ = write!(line, "{}", self.first);
        } else {
            let _ = write!(line, "{}-{}", self.first, self.last);
        }
        let _ = writeln!(
            line,
            "\t{}",
            cut(&format!("imports: {}", self.paths.join(", ")))
        );
        line
    }
}

/// An outline being written.
struct Listing<'a> {
    grammar: &'a Grammar,
    source: &'a [u8],
    /// Searches `REACH` levels down from the node it's started at.
    cursor: QueryCursor,
    out: String,
    /// How many declarations are listed.
    listed: usize,
    /// How many were found past the most listed.
    more: usize,
}

impl Listing<'_> {
    /// Lists the declarations under `within`, `depth` declarations deep,
    /// each with those it holds; returns what is imported there.
    ///
    /// A declaration inside one that holds none, a function's own
    /// function, isn't listed. Calls itself for each declaration that
    /// holds others, [`MAX_DEPTH`] deep at most.
    fn list(&mut self, within: Node<'_>, depth: usize) -> Option<Imports> {
        let mut declared: Vec<Declared<'_>> = Vec::new();
        let mut imported: Vec<(Node<'_>, Option<Node<'_>>)> = Vec::new();
        // The comments that start a line: the row each ends on → the row
        // it starts on.
        let mut docs: HashMap<usize, usize> = HashMap::new();
        let mut matches = self
            .cursor
            .matches(&self.grammar.query, within, self.source);
        while let Some(found) = matches.next() {
            let (mut node, mut name, mut path, mut import) = (None, None, None, None);
            for capture in found.captures() {
                match self.grammar.capture(capture.index) {
                    Capture::Definition { holds } => node = Some((capture.node, holds)),
                    Capture::Name => name = Some(capture.node),
                    Capture::Path => path = Some(capture.node),
                    Capture::Import => import = Some(capture.node),
                    Capture::Doc => {
                        if let Some((first, last)) = doc_rows(capture.node, self.source) {
                            docs.insert(last, first);
                        }
                    }
                    Capture::Other => {}
                }
            }
            if let Some(import) = import {
                imported.push((import, path));
            }
            let Some((node, holds)) = node else { continue };
            let pattern = self
                .grammar
                .patterns
                .get(found.pattern_index)
                .copied()
                .unwrap_or_default();
            let one_line = node.start_position().row == node.end_position().row;
            if node.id() != within.id() {
                declared.push(Declared {
                    node,
                    name,
                    holds,
                    whole: pattern.whole,
                    listed: !(pattern.hidden || pattern.long && one_line),
                });
            }
        }
        // In the file's order, a declaration before those inside it, and
        // found twice, as the pattern that lists it found it.
        declared.sort_by_key(|d| {
            (
                d.node.start_byte(),
                std::cmp::Reverse(d.node.end_byte()),
                !d.listed,
            )
        });

        let mut imports: Option<Imports> = None;
        // (Where the last declaration listed ends: what starts before is
        // inside it.)
        let mut covered = 0;
        for found in declared {
            let node = found.node;
            if node.start_byte() < covered {
                continue;
            }
            covered = node.end_byte();
            for (import, path) in
                imported.extract_if(.., |(i, _)| i.end_byte() <= node.start_byte())
            {
                note_import(&mut imports, import, path, self.source);
            }
            // (An import inside the declaration isn't the file's.)
            imported.retain(|(i, _)| i.start_byte() >= covered);
            if !found.listed {
                continue;
            }
            if self.listed == MAX_LISTED {
                self.more += 1;
                continue;
            }
            self.listed += 1;
            let mut first = node.start_position().row;
            while let Some(above) = first.checked_sub(1).and_then(|row| docs.get(&row)) {
                first = *above;
            }
            let (first, last) = (first + 1, node.end_position().row + 1);
            if first == last {
                let _ = write!(self.out, "{first}");
            } else {
                let _ = write!(self.out, "{first}-{last}");
            }
            let shown = signature(&found, self.source);
            let _ = writeln!(self.out, "\t{}{shown}", "  ".repeat(depth));
            if found.holds && depth + 1 < MAX_DEPTH {
                self.list(node, depth + 1);
            }
        }
        for (import, path) in imported {
            note_import(&mut imports, import, path, self.source);
        }
        imports
    }
}

/// The rows comment `node` starts and ends on, when it starts its line:
/// one after code on the same line is about that code.
fn doc_rows(node: Node<'_>, source: &[u8]) -> Option<(usize, usize)> {
    let start = node.start_position();
    let before = source.get(node.start_byte().checked_sub(start.column)?..node.start_byte())?;
    if !before.iter().all(u8::is_ascii_whitespace) {
        return None;
    }
    Some((start.row, last_row(node)))
}

/// The row `node`'s text ends on. Some grammars end a comment or an
/// include at the start of the line after it.
fn last_row(node: Node<'_>) -> usize {
    let end = node.end_position();
    if end.column == 0 && end.row > node.start_position().row {
        end.row - 1
    } else {
        end.row
    }
}

/// Adds `import` to `imports`, as `path` when the language marks what is
/// imported, else as its own text after its first word.
fn note_import(
    imports: &mut Option<Imports>,
    import: Node<'_>,
    path: Option<Node<'_>>,
    source: &[u8],
) {
    let text = match path {
        Some(path) => path.utf8_text(source).unwrap_or_default(),
        None => import
            .utf8_text(source)
            .unwrap_or_default()
            .split_once(char::is_whitespace)
            .map_or("", |(_, rest)| rest),
    };
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let text = text.trim_end_matches(';').trim_matches(['"', '\'', '`']);
    let (first, last) = (import.start_position().row + 1, last_row(import) + 1);
    let imports = imports.get_or_insert(Imports {
        first,
        last,
        paths: Vec::new(),
    });
    imports.first = imports.first.min(first);
    imports.last = imports.last.max(last);
    if !text.is_empty() && !imports.paths.iter().any(|p| p == text) {
        imports.paths.push(text.to_owned());
    }
}

/// `text` as long as the outline shows a line, with an ellipsis when it's
/// longer.
fn cut(text: &str) -> String {
    let mut line: String = text.chars().take(MAX_SHOWN).collect();
    if text.chars().count() > MAX_SHOWN {
        line.push('…');
    }
    line
}

/// Declaration `found` as the outline shows it: its text up to its body,
/// or all of it when it's shown whole, on one line; with its name when
/// that comes only after the body.
fn signature(found: &Declared<'_>, source: &[u8]) -> String {
    let node = found.node;
    let start = node.start_byte();
    // What follows the declaration's own words: its body, or the value a
    // constant is given.
    let end = ["body", "value"]
        .iter()
        .find_map(|field| node.child_by_field_name(field))
        .map_or_else(|| node.end_byte(), |inside| inside.start_byte());
    let words = String::from_utf8_lossy(source.get(start..end).unwrap_or_default());
    let one_line = |text: &str| -> String {
        let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
        text.trim_end_matches(['{', ':', '=', ' ']).to_owned()
    };
    let mut text = one_line(words.lines().next().unwrap_or_default());
    if words.lines().nth(1).is_some() && (found.whole || node.child_by_field_name("body").is_some())
    {
        // A declaration written over several lines, all of it.
        text = one_line(&words);
    } else if node.start_position().row != node.end_position().row
        && let Some(name) = found.name.and_then(|name| name.utf8_text(source).ok())
        && !text.contains(name)
    {
        // `typedef struct {` names its type on its last line.
        text = format!("{text} … {name}");
    }
    // (Go writes `type` once for a group of types.)
    let prefix = if matches!(node.kind(), "type_spec" | "type_alias") {
        "type "
    } else {
        ""
    };
    cut(&format!("{prefix}{text}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The outline of `source` in a file called `name`.
    fn outline(name: &str, source: &str) -> String {
        of(Path::new(name), source).unwrap_or_default()
    }

    #[test]
    fn rust_lists_items_and_what_impls_and_modules_hold() {
        let source = "\
/// Docs.
pub struct Point {
    x: i32,
}

impl Point {
    pub fn new(
        x: i32,
    ) -> Self {
        let inner = |a: i32| a;
        Self { x: inner(x) }
    }
}

const LIMIT: usize = 4;

mod tests {
    fn checks() {}
}
";
        assert_eq!(
            outline("a.rs", source),
            "1-4\tpub struct Point\n\
             6-13\timpl Point\n\
             7-12\t  pub fn new( x: i32, ) -> Self\n\
             15\tconst LIMIT: usize\n\
             17-19\tmod tests\n\
             18\t  fn checks()\n"
        );
    }

    #[test]
    fn python_lists_classes_methods_and_decorated_functions() {
        let source = "\
import os

class Reader(Base):
    def read(self, n: int) -> bytes:
        def helper():
            pass
        return b''

@cached
def main():
    pass
";
        assert_eq!(
            outline("a.py", source),
            "1\timports: os\n\
             3-7\tclass Reader(Base)\n\
             4-7\t  def read(self, n: int) -> bytes\n\
             9-11\tdef main()\n"
        );
    }

    #[test]
    fn typescript_lists_exports_and_functions_held_in_variables() {
        let source = "\
const one = 1;
export const load = async (id: string) => {
  return id;
};
export interface Shape {
  area(): number;
}
export class Box implements Shape {
  area(): number {
    return 1;
  }
}
type Id = string;
";
        assert_eq!(
            outline("a.ts", source),
            "2-4\tconst load = async (id: string) =>\n\
             5-7\tinterface Shape\n\
             6\t  area(): number\n\
             8-12\tclass Box implements Shape\n\
             9-11\t  area(): number\n\
             13\ttype Id\n"
        );
        assert!(outline("a.tsx", "function View() {\n  return <b>hi</b>;\n}\n").contains("View"));
        assert!(outline("a.js", "function go() {\n}\n").starts_with("1-2\tfunction go()"));
    }

    #[test]
    fn go_swift_c_and_java_list_their_declarations() {
        let go = "package a\n\ntype Point struct {\n\tX int\n}\n\nfunc (p Point) Len() int {\n\treturn 1\n}\n";
        assert_eq!(
            outline("a.go", go),
            "3-5\ttype Point struct\n7-9\tfunc (p Point) Len() int\n"
        );

        let swift =
            "struct Point {\n    var x: Int\n    func len() -> Int {\n        return 1\n    }\n}\n";
        assert_eq!(
            outline("a.swift", swift),
            "1-6\tstruct Point\n3-5\t  func len() -> Int\n"
        );

        let c = "\
#include <stdio.h>
int count;
typedef struct {
    int x;
} point;
static int len(const point *p);
static int len(const point *p) {
    return p->x;
}
";
        assert_eq!(
            outline("a.c", c),
            "1\timports: <stdio.h>\n\
             3-5\ttypedef struct … point\n\
             6\tstatic int len(const point *p);\n\
             7-9\tstatic int len(const point *p)\n"
        );

        let cpp =
            "namespace geo {\nclass Point {\npublic:\n    int len() const;\n    int x;\n};\n}\n";
        assert_eq!(
            outline("a.hpp", cpp),
            "1-7\tnamespace geo\n2-6\t  class Point\n4\t    int len() const;\n"
        );

        let java = "class Point {\n    int x;\n    Point(int x) {\n        this.x = x;\n    }\n    int len() {\n        return x;\n    }\n}\n";
        assert_eq!(
            outline("A.java", java),
            "1-9\tclass Point\n3-5\t  Point(int x)\n6-8\t  int len()\n"
        );
    }

    #[test]
    fn every_language_has_a_query_its_grammar_takes() {
        for lang in Lang::ALL {
            let query = lang.query().concat();
            if let Err(e) = Query::new(&lang.language(), &query) {
                panic!("{lang:?}: {e}");
            }
            assert!(lang.grammar().is_some(), "{lang:?}");
        }
    }

    #[test]
    fn what_a_file_imports_comes_first_on_one_line() {
        let rust = "use std::fmt;\nuse std::{fs, io};\n\nfn f() {\n    use std::path::Path;\n}\n";
        assert_eq!(
            outline("a.rs", rust),
            "1-2\timports: std::fmt, std::{fs, io}\n4-6\tfn f()\n"
        );
        let python =
            "import os, sys\nfrom . import util\nfrom a.b import c\n\ndef f():\n    pass\n";
        assert!(outline("a.py", python).starts_with("1-3\timports: os, sys, ., a.b\n"));
        let script = "import a from './a';\nimport './b.css';\nfunction f() {\n}\n";
        assert!(outline("a.ts", script).starts_with("1-2\timports: ./a, ./b.css\n"));
        assert!(outline("a.js", script).starts_with("1-2\timports: ./a, ./b.css\n"));
        let go = "package a\n\nimport (\n\t\"fmt\"\n\tio \"io\"\n)\n\nfunc F() {\n}\n";
        assert!(outline("a.go", go).starts_with("4-5\timports: fmt, io\n"));
        let swift = "import Foundation\nimport UIKit\n\nfunc f() {\n}\n";
        assert!(outline("a.swift", swift).starts_with("1-2\timports: Foundation, UIKit\n"));
        let cpp = "#include <vector>\n#include \"point.h\"\n\nint len();\n";
        assert!(outline("a.cpp", cpp).starts_with("1-2\timports: <vector>, point.h\n"));
        let java = "import java.util.List;\nimport static a.B.c;\n\nclass A {\n}\n";
        assert!(
            outline("A.java", java).starts_with("1-2\timports: java.util.List, static a.B.c\n")
        );

        // Many are cut at a line's length.
        let many = (0..60).fold(String::new(), |mut all, n| {
            let _ = writeln!(all, "import module_number_{n}");
            all
        });
        let listed = outline("a.py", &format!("{many}def f():\n    pass\n"));
        let first = listed.lines().next().expect("a line");
        assert!(
            first.starts_with("1-60\timports: module_number_0, "),
            "{first}"
        );
        assert!(
            first.ends_with('…') && first.chars().count() < MAX_SHOWN + 10,
            "{first}"
        );
    }

    #[test]
    fn a_declarations_lines_start_at_the_comments_above_it() {
        let rust = "\
//! The module.

// Not about the function: a blank line follows.

/// Adds.
///
/// Twice.
#[inline]
#[must_use]
fn add() {}
const X: u8 = 1; // About X.
fn next() {}
";
        assert_eq!(
            outline("a.rs", rust),
            "5-10\tfn add()\n11\tconst X: u8\n12\tfn next()\n"
        );

        let script = "\
/**
 * A box.
 */
export class Box {
  // Its area.
  area() {
    return 1;
  }
}
";
        assert_eq!(outline("a.ts", script), "1-9\tclass Box\n5-8\t  area()\n");
        let go = "package a\n\n// F does it.\nfunc F() {\n}\n";
        assert_eq!(outline("a.go", go), "3-5\tfunc F()\n");
        let java = "/** A point. */\nclass Point {\n    // Its length.\n    int len() {\n        return 1;\n    }\n}\n";
        assert_eq!(
            outline("A.java", java),
            "1-7\tclass Point\n3-6\t  int len()\n"
        );
    }

    #[test]
    fn what_is_declared_inside_a_function_is_left_out() {
        let rust = "fn outer() {\n    fn inner() {}\n    struct Local;\n}\n";
        assert_eq!(outline("a.rs", rust), "1-4\tfn outer()\n");
        // A declaration deep inside something that isn't one is too.
        let script = "describe('x', () => {\n  it('y', () => {\n    if (a) {\n      function deep() {\n      }\n    }\n  });\n});\nfunction top() {\n}\n";
        assert_eq!(outline("a.js", script), "9-10\tfunction top()\n");
        // C lists a function behind pointers, and no variable.
        let c = "int count;\nint *find(void);\nchar **names(void);\nstruct stat *st;\n";
        assert_eq!(
            outline("a.c", c),
            "2\tint *find(void);\n3\tchar **names(void);\n"
        );
        // A variable on one line isn't listed, and neither is what it holds.
        let held = "const evil = { valueOf() { return 1; } };\nfunction top() {\n}\n";
        assert_eq!(outline("a.js", held), "2-3\tfunction top()\n");
    }

    #[test]
    fn c_shows_a_function_declared_over_several_lines_whole() {
        let c = "\
static int get_atom(State *s,
                    const uint8_t **pp);
struct outer {
    union {
        int a;
    } inner;
    int
    (*compare)(int a, int b);
};
";
        assert_eq!(
            outline("a.c", c),
            "1-2\tstatic int get_atom(State *s, const uint8_t **pp);\n\
             3-9\tstruct outer\n\
             7-8\t  int (*compare)(int a, int b);\n"
        );
        let cpp = "class Table {\n    Table&\n    operator=(const Table&);\n    static Table *&shared();\n};\n";
        assert_eq!(
            outline("a.hpp", cpp),
            "1-5\tclass Table\n\
             2-3\t  Table& operator=(const Table&);\n\
             4\t  static Table *&shared();\n"
        );
    }

    #[test]
    fn other_files_have_no_outline_and_a_long_one_is_cut() {
        assert!(!reads(Path::new("notes.md")));
        assert_eq!(of(Path::new("notes.md"), "# Title\n"), None);
        // Nothing declared.
        assert_eq!(of(Path::new("a.py"), "x = 1\n"), None);
        // A file with a mistake in it is still outlined.
        assert!(outline("a.rs", "fn ok() {}\nfn broken( {\n").contains("fn ok()"));

        let many = "fn f() {}\n".repeat(MAX_LISTED + 7);
        let listed = outline("a.rs", &many);
        assert_eq!(listed.lines().count(), MAX_LISTED + 1);
        assert!(listed.ends_with("(7 more not listed)\n"), "{listed}");

        let wide = format!("fn f({}) {{}}\n", "a: u32, ".repeat(60));
        let shown = outline("a.rs", &wide);
        assert!(shown.trim_end().ends_with('…'), "{shown}");
        assert!(shown.chars().count() < MAX_SHOWN + 10, "{shown}");
    }
}
