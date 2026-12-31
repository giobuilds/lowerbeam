//! A ranked map of a project's definitions, small enough for a tight window.
//!
//! Tree-sitter pulls out definitions and the names a file uses. A file that
//! uses a name another file defines is a link, and PageRank plus the task's
//! own names decides what fits in the budget. The parse is cached by content
//! hash. Paths the grant refuses never appear.
//!
//! The queries below were written for this app. The idea is Aider's repo map
//! and Continue's content-hash cache. This is a new implementation.

use crate::grant::{visible_at, Grant, Resolved};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use tree_sitter::{Language, Parser, Query, QueryCursor, StreamingIterator};

/// The map a tool call renders, unless the caller asks for less.
pub const REPO_MAP_TOKENS: usize = 1024;
/// The map given with the task, when that setting is on.
pub const REPO_MAP_FACT_TOKENS: usize = 512;
/// A call cannot ask for more than this.
pub const REPO_MAP_MAX_TOKENS: usize = 4096;
/// The scan stops after this many source files and says so.
pub const REPO_MAP_MAX_FILES: usize = 2000;
/// A file at least this big is left out of the map.
pub const REPO_MAP_MAX_FILE_BYTES: u64 = 256 * 1024;

pub fn tool_definition() -> Value {
    json!({
        "type": "function",
        "function": {
            "name": "repo_map",
            "description": format!(
                "A short map of the project: the files most connected to the task, with the names they define. Use it before reading a whole file. focus narrows it to paths or names; budget is a token limit, at most {REPO_MAP_MAX_TOKENS}."
            ),
            "parameters": {
                "type": "object",
                "properties": {
                    "focus": { "type": "string", "description": "Paths or names to prefer, separated by spaces. Optional." },
                    "budget": { "type": "number", "description": format!("Token budget, at most {REPO_MAP_MAX_TOKENS}. Defaults to {REPO_MAP_TOKENS}.") }
                }
            }
        }
    })
}

/// The same rough count the rest of the app uses: three characters a token.
pub fn estimate_tokens(text: &str) -> usize {
    text.chars().count().div_ceil(3)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Lang {
    TypeScript,
    Tsx,
    JavaScript,
    Python,
    C,
    Rust,
    Go,
}

impl Lang {
    fn of(name: &str) -> Option<Self> {
        let ext = name.rsplit_once('.').map(|(_, ext)| ext)?;
        Some(match ext {
            "ts" => Lang::TypeScript,
            "tsx" => Lang::Tsx,
            "js" | "jsx" => Lang::JavaScript,
            "py" => Lang::Python,
            "c" | "h" => Lang::C,
            "rs" => Lang::Rust,
            "go" => Lang::Go,
            _ => return None,
        })
    }

    fn language(self) -> Language {
        match self {
            Lang::TypeScript => tree_sitter_typescript::LANGUAGE_TYPESCRIPT.into(),
            Lang::Tsx => tree_sitter_typescript::LANGUAGE_TSX.into(),
            Lang::JavaScript => tree_sitter_javascript::LANGUAGE.into(),
            Lang::Python => tree_sitter_python::LANGUAGE.into(),
            Lang::C => tree_sitter_c::LANGUAGE.into(),
            Lang::Rust => tree_sitter_rust::LANGUAGE.into(),
            Lang::Go => tree_sitter_go::LANGUAGE.into(),
        }
    }

    /// Definitions and references. A pattern a grammar does not have is skipped.
    fn patterns(self) -> &'static [&'static str] {
        match self {
            Lang::TypeScript | Lang::Tsx => &[
                "(function_declaration name: (identifier) @def)",
                "(class_declaration name: (type_identifier) @def)",
                "(method_definition name: (property_identifier) @def)",
                "(type_alias_declaration name: (type_identifier) @def)",
                "(interface_declaration name: (type_identifier) @def)",
                "(variable_declarator name: (identifier) @def)",
                "(call_expression function: (identifier) @ref)",
            ],
            Lang::JavaScript => &[
                "(function_declaration name: (identifier) @def)",
                "(class_declaration name: (identifier) @def)",
                "(method_definition name: (property_identifier) @def)",
                "(variable_declarator name: (identifier) @def)",
                "(call_expression function: (identifier) @ref)",
            ],
            Lang::Python => &[
                "(function_definition name: (identifier) @def)",
                "(class_definition name: (identifier) @def)",
                "(call function: (identifier) @ref)",
            ],
            Lang::C => &[
                "(function_definition declarator: (function_declarator declarator: (identifier) @def))",
                "(call_expression function: (identifier) @ref)",
            ],
            Lang::Rust => &[
                "(function_item name: (identifier) @def)",
                "(struct_item name: (type_identifier) @def)",
                "(enum_item name: (type_identifier) @def)",
                "(call_expression function: (identifier) @ref)",
            ],
            Lang::Go => &[
                "(function_declaration name: (identifier) @def)",
                "(method_declaration name: (field_identifier) @def)",
                "(type_spec name: (type_identifier) @def)",
                "(call_expression function: (identifier) @ref)",
            ],
        }
    }
}

/// Definitions that `search` finds and the map leaves out, to stay short.
fn more_patterns(lang: Lang) -> &'static [&'static str] {
    match lang {
        Lang::TypeScript | Lang::Tsx => &[
            "(abstract_class_declaration name: (type_identifier) @def)",
            "(enum_declaration name: (identifier) @def)",
            "(function_signature name: (identifier) @def)",
            "(generator_function_declaration name: (identifier) @def)",
            "(public_field_definition name: (property_identifier) @def)",
        ],
        Lang::JavaScript => &["(generator_function_declaration name: (identifier) @def)", "(field_definition property: (property_identifier) @def)"],
        Lang::Python => &[
            "(module (expression_statement (assignment left: (identifier) @def)))",
            "(class_definition body: (block (expression_statement (assignment left: (identifier) @def))))",
        ],
        Lang::C => &[
            "(function_definition declarator: (pointer_declarator declarator: (function_declarator declarator: (identifier) @def)))",
            "(struct_specifier name: (type_identifier) @def body: (_))",
            "(union_specifier name: (type_identifier) @def body: (_))",
            "(enum_specifier name: (type_identifier) @def body: (_))",
            "(type_definition declarator: (type_identifier) @def)",
            "(preproc_def name: (identifier) @def)",
            "(preproc_function_def name: (identifier) @def)",
        ],
        Lang::Rust => &[
            "(function_signature_item name: (identifier) @def)",
            "(trait_item name: (type_identifier) @def)",
            "(type_item name: (type_identifier) @def)",
            "(union_item name: (type_identifier) @def)",
            "(enum_variant name: (identifier) @def)",
            "(const_item name: (identifier) @def)",
            "(static_item name: (identifier) @def)",
            "(mod_item name: (identifier) @def)",
            "(macro_definition name: (identifier) @def)",
        ],
        Lang::Go => &["(const_spec name: (identifier) @def)", "(var_spec name: (identifier) @def)", "(type_alias name: (type_identifier) @def)"],
    }
}

/// Where one name is in one file. Lines are counted from 0.
#[derive(Debug, Default)]
pub struct Places {
    /// The first and the last line of each definition.
    pub defined: Vec<(usize, usize)>,
    /// Lines that use the name, without those that define it.
    pub used: Vec<usize>,
}

/// Finds a name in source files. Comments and strings do not count.
#[derive(Default)]
pub struct Finder {
    known: HashMap<Lang, (Parser, Vec<Query>)>,
}

impl Finder {
    /// None when this kind of file cannot be parsed.
    pub fn find(&mut self, file_name: &str, text: &str, name: &str) -> Option<Places> {
        let lang = Lang::of(file_name)?;
        let (parser, queries) = self.known.entry(lang).or_insert_with(|| {
            let language = lang.language();
            let mut parser = Parser::new();
            let _ = parser.set_language(&language);
            let definitions = lang.patterns().iter().chain(more_patterns(lang)).filter(|pattern| pattern.contains("@def"));
            (parser, definitions.filter_map(|pattern| Query::new(&language, pattern).ok()).collect())
        });
        let tree = parser.parse(text, None)?;
        let bytes = text.as_bytes();
        let mut places = Places::default();
        for query in queries.iter() {
            let mut cursor = QueryCursor::new();
            let mut captures = cursor.captures(query, tree.root_node(), bytes);
            while let Some((found, index)) = captures.next() {
                let node = found.captures[*index].node;
                if node.utf8_text(bytes) != Ok(name) {
                    continue;
                }
                let mut whole = node.parent().unwrap_or(node);
                // In C the name is inside a declarator, and that inside the function.
                while whole.kind().ends_with("_declarator") && whole.kind() != "variable_declarator" {
                    let Some(outer) = whole.parent() else { break };
                    whole = outer;
                }
                places.defined.push((node.start_position().row, whole.end_position().row));
            }
        }
        places.defined.sort_unstable();
        places.defined.dedup_by_key(|(line, _)| *line);
        let mut stack = vec![tree.root_node()];
        while let Some(node) = stack.pop() {
            if node.child_count() > 0 {
                stack.extend((0..node.child_count()).filter_map(|i| node.child(i as _)));
            } else if node.kind().ends_with("identifier") && node.utf8_text(bytes) == Ok(name) {
                places.used.push(node.start_position().row);
            }
        }
        places.used.sort_unstable();
        places.used.dedup();
        places.used.retain(|line| !places.defined.iter().any(|(defined, _)| defined == line));
        Some(places)
    }
}

#[derive(Clone, Debug)]
struct Def {
    name: String,
    signature: String,
}

#[derive(Clone, Debug)]
struct SymbolFile {
    path: String,
    hash: String,
    defs: Vec<Def>,
    refs: Vec<String>,
}

/// Parsed files by real path, kept while their content hash holds.
fn cache() -> &'static Mutex<HashMap<PathBuf, SymbolFile>> {
    static CACHE: OnceLock<Mutex<HashMap<PathBuf, SymbolFile>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

#[derive(Default)]
pub struct Options<'a> {
    /// Paths or names to rank higher.
    pub focus: &'a str,
    /// Names from the task, ranked the same way as focus.
    pub task: &'a str,
    /// Files the run has already read or edited, also ranked higher.
    pub touched: &'a [String],
    pub budget: Option<usize>,
    /// How many source files to read. The tool does not set this.
    pub max_files: Option<usize>,
}

/// The map as the model sees it, within the budget.
pub fn render(grant: &Grant, options: &Options) -> String {
    let budget = clamp_budget(options.budget);
    let max_files = options.max_files.unwrap_or(REPO_MAP_MAX_FILES);
    let (files, capped) = scan(grant, max_files);
    let focus = tokens_of(&format!("{} {}", options.focus, options.task));
    let touched: HashSet<&str> = options.touched.iter().map(String::as_str).collect();
    let ranked = rank(&files, &focus, &touched);
    let mut blocks: Vec<String> = Vec::new();
    for file in ranked {
        let mut block = file.path.clone();
        for def in file.defs.iter().take(8) {
            block.push_str("\n  ");
            block.push_str(&def.signature);
        }
        let next = if blocks.is_empty() { block.clone() } else { format!("{}\n\n{block}", blocks.join("\n\n")) };
        if estimate_tokens(&next) > budget {
            if blocks.is_empty() && estimate_tokens(&file.path) <= budget {
                blocks.push(file.path.clone());
            }
            break;
        }
        blocks.push(block);
    }
    let body = if blocks.is_empty() { "No source files in the grant.".to_string() } else { blocks.join("\n\n") };
    if capped {
        let counted = if max_files == 1 { "1 file".to_string() } else { format!("{max_files} files") };
        format!("{body}\n\n(stopped after {counted})")
    } else {
        body
    }
}

/// The `repo_map` tool: `(ok, content)`.
pub fn tool(grant: &Grant, args: &Value, touched: &[String]) -> (bool, String) {
    let focus = args.get("focus").and_then(Value::as_str).unwrap_or("");
    let budget = args.get("budget").and_then(Value::as_f64).unwrap_or(REPO_MAP_TOKENS as f64);
    if budget > REPO_MAP_MAX_TOKENS as f64 {
        return (false, format!("The budget cannot be more than {REPO_MAP_MAX_TOKENS} tokens."));
    }
    let budget = if budget.is_finite() && budget >= 1.0 { Some(budget as usize) } else { None };
    (true, render(grant, &Options { focus, touched, budget, ..Options::default() }))
}

fn scan(grant: &Grant, max_files: usize) -> (Vec<SymbolFile>, bool) {
    let mut found = Vec::new();
    let mut parsers: HashMap<Lang, Parser> = HashMap::new();
    let mut stack = vec![grant.real_root.clone()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = fs::read_dir(&dir) else { continue };
        let mut entries: Vec<_> = entries.flatten().collect();
        entries.sort_by_key(|e| e.file_name());
        // Reversed so the walk pops in name order.
        for entry in entries.into_iter().rev() {
            let abs = entry.path();
            if !visible_at(&abs) {
                continue;
            }
            let Ok(kind) = entry.file_type() else { continue };
            if kind.is_dir() {
                stack.push(abs);
                continue;
            }
            if !kind.is_file() {
                continue;
            }
            let Some(lang) = Lang::of(&entry.file_name().to_string_lossy()) else { continue };
            let Resolved::Ok { path, relative } = grant.resolve(&grant.name_for(&abs)) else { continue };
            if fs::metadata(&path).map(|m| m.len() >= REPO_MAP_MAX_FILE_BYTES).unwrap_or(true) {
                continue;
            }
            if found.len() >= max_files {
                return (found, true);
            }
            let Ok(text) = fs::read_to_string(&path) else { continue };
            found.push(symbols_of(&mut parsers, &path, relative, &text, lang));
        }
    }
    (found, false)
}

fn symbols_of(parsers: &mut HashMap<Lang, Parser>, real: &Path, path: String, text: &str, lang: Lang) -> SymbolFile {
    let hash: String = Sha256::digest(text.as_bytes()).iter().map(|b| format!("{b:02x}")).collect();
    if let Some(cached) = cache().lock().unwrap_or_else(|e| e.into_inner()).get(real) {
        if cached.hash == hash && cached.path == path {
            return cached.clone();
        }
    }
    let language = lang.language();
    let parser = parsers.entry(lang).or_insert_with(|| {
        let mut parser = Parser::new();
        let _ = parser.set_language(&language);
        parser
    });
    let mut defs = Vec::new();
    let mut refs = Vec::new();
    if let Some(tree) = parser.parse(text, None) {
        let bytes = text.as_bytes();
        for pattern in lang.patterns() {
            let Ok(query) = Query::new(&language, pattern) else { continue };
            let mut cursor = QueryCursor::new();
            let mut captures = cursor.captures(&query, tree.root_node(), bytes);
            while let Some((found, index)) = captures.next() {
                let capture = found.captures[*index];
                let Ok(name) = capture.node.utf8_text(bytes) else { continue };
                if name.is_empty() || name.len() > 80 {
                    continue;
                }
                match query.capture_names()[capture.index as usize] {
                    "def" => {
                        let signature = capture
                            .node
                            .parent()
                            .and_then(|parent| parent.utf8_text(bytes).ok())
                            .and_then(|whole| whole.lines().next())
                            .map(|line| line.chars().take(120).collect())
                            .unwrap_or_else(|| name.to_string());
                        defs.push(Def { name: name.to_string(), signature });
                    }
                    "ref" => refs.push(name.to_string()),
                    _ => {}
                }
            }
        }
    }
    let file = SymbolFile { path, hash, defs, refs };
    cache().lock().unwrap_or_else(|e| e.into_inner()).insert(real.to_path_buf(), file.clone());
    file
}

fn rank<'a>(files: &'a [SymbolFile], focus: &HashSet<String>, touched: &HashSet<&str>) -> Vec<&'a SymbolFile> {
    let mut defined_by: HashMap<&str, Vec<&str>> = HashMap::new();
    for file in files {
        for def in &file.defs {
            defined_by.entry(def.name.as_str()).or_default().push(file.path.as_str());
        }
    }
    let mut inbound: HashMap<&str, Vec<(&str, f64)>> = files.iter().map(|f| (f.path.as_str(), Vec::new())).collect();
    for file in files {
        let mut to: Vec<&str> = Vec::new();
        for reference in &file.refs {
            for target in defined_by.get(reference.as_str()).into_iter().flatten() {
                if *target != file.path && !to.contains(target) {
                    to.push(target);
                }
            }
        }
        if to.is_empty() {
            continue;
        }
        let weight = 1.0 / to.len() as f64;
        for target in to {
            if let Some(edges) = inbound.get_mut(target) {
                edges.push((file.path.as_str(), weight));
            }
        }
    }
    let n = files.len().max(1) as f64;
    let named: HashMap<&str, bool> = files
        .iter()
        .map(|file| {
            let base = file.path.rsplit('/').next().unwrap_or(&file.path);
            let hit = file.defs.iter().any(|d| focus.contains(&d.name))
                || focus.contains(base)
                || focus.iter().any(|item| file.path.ends_with(item.as_str()))
                || touched.contains(file.path.as_str());
            (file.path.as_str(), hit)
        })
        .collect();
    let mut score: HashMap<&str, f64> = files.iter().map(|f| (f.path.as_str(), 1.0 / n)).collect();
    for _ in 0..20 {
        let mut next = HashMap::new();
        for file in files {
            let from_others: f64 = inbound[file.path.as_str()].iter().map(|(from, weight)| score[from] * weight).sum();
            let mut value = (1.0 - 0.85) / n + 0.85 * from_others;
            if named[file.path.as_str()] {
                value += 1.0;
            }
            next.insert(file.path.as_str(), value);
        }
        score = next;
    }
    let mut ranked: Vec<&SymbolFile> = files.iter().collect();
    ranked.sort_by(|a, b| {
        score[b.path.as_str()]
            .partial_cmp(&score[a.path.as_str()])
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.path.cmp(&b.path))
    });
    ranked
}

fn tokens_of(text: &str) -> HashSet<String> {
    text.split(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '/' | '-')))
        .filter(|token| token.len() > 1)
        .map(str::to_string)
        .collect()
}

fn clamp_budget(budget: Option<usize>) -> usize {
    match budget {
        Some(b) if b >= 1 => b.min(REPO_MAP_MAX_TOKENS),
        _ => REPO_MAP_TOKENS,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn project(label: &str, files: &[(&str, &str)]) -> PathBuf {
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
        let root = std::env::temp_dir().join(format!("lb-map-{label}-{}-{nanos}", std::process::id()));
        for (path, text) in files {
            let file = root.join(path);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, text).unwrap();
        }
        root
    }

    #[test]
    fn every_language_yields_its_definitions() {
        let root = project(
            "langs",
            &[
                ("a.ts", "export function alpha(x: number) { return x }\ninterface Shape {}\n"),
                ("b.tsx", "function Card() { return <div/> }\n"),
                ("c.js", "class Beta {}\n"),
                ("d.py", "def gamma():\n    pass\n"),
                ("e.c", "int delta(void) { return 0; }\n"),
                ("f.rs", "fn epsilon() {}\nstruct Zeta;\n"),
                ("g.go", "package main\nfunc eta() {}\n"),
            ],
        );
        let grant = Grant::open(&root, "inspect", &[]).unwrap();
        let map = render(&grant, &Options { budget: Some(4096), ..Options::default() });
        for name in ["alpha(x: number)", "interface Shape", "function Card", "class Beta", "def gamma", "delta(void)", "fn epsilon", "struct Zeta", "func eta"] {
            assert!(map.contains(name), "{name} missing from:\n{map}");
        }
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn every_kind_of_definition_is_found_with_its_lines() {
        let mut finder = Finder::default();
        for (file, text, names) in [
            ("a.ts", "export abstract class A {\n  size = 1\n  run() {}\n}\nenum B { x }\ndeclare function c(): void\nfunction* d() {}\nexport const e = () => 1\ntype F = 1\ninterface G {}\n", "A size run B c d e F G"),
            ("a.js", "class A {\n  size = 1\n}\nfunction* d() {}\nlet e = 1\n", "A size d e"),
            ("a.py", "LIMIT = 3\nclass A:\n    size = 1\n    def run(self):\n        pass\n", "LIMIT A size run"),
            ("a.c", "#define LIMIT 3\n#define TWICE(x) (x)\nstruct a { int x; };\nenum b { ONE };\nunion c { int x; };\ntypedef struct a d;\nchar *name(void) { return 0; }\nint main(void) { return 0; }\n", "LIMIT TWICE a b c d name main"),
            ("a.rs", "const LIMIT: u8 = 3;\nstatic S: u8 = 1;\ntrait T { fn need(&self); }\ntype U = u8;\nunion V { a: u8 }\nenum E { One }\nmod m {}\nmacro_rules! mac { () => {} }\nfn f() {}\nstruct W;\n", "LIMIT S T need U V E One m mac f W"),
            ("a.go", "package main\nconst Limit = 3\nvar count = 1\ntype T struct{}\ntype U = T\nfunc (t T) Run() {}\nfunc f() {}\n", "Limit count T U Run f"),
        ] {
            for name in names.split(' ') {
                let found = finder.find(file, text, name).unwrap();
                assert_eq!(found.defined.len(), 1, "{name} in {file}: {found:?}");
            }
        }
        let places = finder.find("b.rs", "fn total(\n    a: u8,\n) -> u8 {\n    a\n}\nfn b() {\n    // total\n    assert_eq!(total(1), \"total\".len());\n    totals();\n    self::total(2); total(3);\n}\n", "total").unwrap();
        assert_eq!((places.defined, places.used), (vec![(0, 4)], vec![7, 9]), "not in a comment, a string or a longer name");
        assert_eq!(finder.find("b.c", "static int\ntotal(void)\n{\n  return 0;\n}\n", "total").unwrap().defined, [(1, 4)]);
        assert!(finder.find("notes.md", "total", "total").is_none());
    }

    #[test]
    fn a_file_others_call_into_ranks_first_and_the_task_moves_a_file_up() {
        let root = project(
            "rank",
            &[
                ("core.ts", "export function shared() {}\n"),
                ("one.ts", "shared()\nexport function one() {}\n"),
                ("two.ts", "shared()\nexport function two() {}\n"),
                ("zlast.ts", "export function unrelatedHelper() {}\n"),
            ],
        );
        let grant = Grant::open(&root, "inspect", &[]).unwrap();
        let map = render(&grant, &Options { budget: Some(4096), ..Options::default() });
        assert!(map.starts_with("core.ts"), "{map}");
        let asked = render(&grant, &Options { task: "fix unrelatedHelper please", budget: Some(4096), ..Options::default() });
        assert!(asked.starts_with("zlast.ts"), "{asked}");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn the_budget_cuts_the_map_and_the_file_cap_says_so() {
        let files: Vec<(String, String)> = (0..30).map(|i| (format!("f{i:02}.py"), format!("def function_number_{i}():\n    pass\n"))).collect();
        let borrowed: Vec<(&str, &str)> = files.iter().map(|(a, b)| (a.as_str(), b.as_str())).collect();
        let root = project("budget", &borrowed);
        let grant = Grant::open(&root, "inspect", &[]).unwrap();
        let small = render(&grant, &Options { budget: Some(40), ..Options::default() });
        assert!(estimate_tokens(&small) <= 40, "{small}");
        let capped = render(&grant, &Options { budget: Some(4096), max_files: Some(5), ..Options::default() });
        assert!(capped.ends_with("(stopped after 5 files)"), "{capped}");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn secrets_and_excluded_folders_never_appear() {
        let root = project(
            "secrets",
            &[("src/app.py", "def visible():\n    pass\n"), (".env.py", "def leaked():\n    pass\n"), ("node_modules/pkg/x.js", "function vendored() {}\n")],
        );
        let grant = Grant::open(&root, "inspect", &[]).unwrap();
        let map = render(&grant, &Options { budget: Some(4096), ..Options::default() });
        assert!(map.contains("def visible"), "{map}");
        assert!(!map.contains("leaked") && !map.contains("vendored"), "{map}");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn the_tool_refuses_an_oversized_budget_and_an_empty_project_says_so() {
        let root = project("tool", &[("README.md", "hi")]);
        let grant = Grant::open(&root, "inspect", &[]).unwrap();
        let (ok, text) = tool(&grant, &json!({ "budget": 99999 }), &[]);
        assert!(!ok && text.contains("4096"), "{text}");
        let (ok, text) = tool(&grant, &json!({}), &[]);
        assert!(ok);
        assert_eq!(text, "No source files in the grant.");
        let _ = fs::remove_dir_all(&root);
    }
}
