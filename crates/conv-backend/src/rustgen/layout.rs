//! Where every source file and symbol goes: the one place that decides output
//! paths, module names and item names. It depends only on the indexed files, so
//! `plan`, `scaffold` and the C# rules all get the same answer.

use std::collections::{BTreeMap, BTreeSet};

use conv_core::model::{FileIndex, Plan, Symbol, SymbolId, SymbolKind};

use super::ident::{allow_lint, bare, ident};

/// Module names of the writer's own files.
/// The setting of the `Program.cs` that is the app, in a solution with several
/// programs (`csharp/hosts.rs`).
const MAIN_PROGRAM: &str = "main_program";
const OWN_MODULES: &[&str] = &["conv_db", "conv_front", "conv_routes", "conv_runtime"];
/// A module with the name of one of these would hide the crate.
const CRATES: &[&str] = &[
    "alloc",
    "axum",
    "bb8",
    "bb8_tiberius",
    "chrono",
    "core",
    "rust_decimal",
    "serde",
    "serde_json",
    "sqlx",
    "std",
    "tiberius",
    "tokio",
    "tokio_util",
    "tracing",
    "tracing_subscriber",
    "uuid",
];
/// Names the written code uses on their own, from the prelude, the primitive
/// types and `conv_runtime`. A type or module of one of them would take its
/// place.
const USED_NAMES: &[&str] = &[
    "AppError",
    "AppResult",
    "AsMut",
    "AsRef",
    "Box",
    "Clone",
    "Copy",
    "Debug",
    "Default",
    "DoubleEndedIterator",
    "Drop",
    "Eq",
    "Err",
    "ExactSizeIterator",
    "Extend",
    "Fn",
    "FnMut",
    "FnOnce",
    "From",
    "FromIterator",
    "Future",
    "Hash",
    "Into",
    "IntoIterator",
    "Iterator",
    "None",
    "Ok",
    "Option",
    "Ord",
    "PartialEq",
    "PartialOrd",
    "Send",
    "Sized",
    "Some",
    "StatusCode",
    "String",
    "Sync",
    "ToOwned",
    "ToString",
    "TryFrom",
    "TryInto",
    "Unpin",
    "Vec",
    "bool",
    "char",
    "f32",
    "f64",
    "i128",
    "i16",
    "i32",
    "i64",
    "i8",
    "isize",
    "str",
    "u128",
    "u16",
    "u32",
    "u64",
    "u8",
    "usize",
];
pub(super) const MAIN: &str = "src/main.rs";
/// The file of the router, and so of the route mapping stubs.
pub(super) const ROUTES: &str = "src/conv_routes.rs";

/// Where one symbol goes.
#[derive(Debug, Clone, PartialEq)]
pub struct Placed {
    pub output_path: String,
    /// Inline modules inside the file, outermost first.
    pub module: Vec<String>,
    /// The Rust identifier, `r#` included.
    pub name: String,
    /// Why the name differs from the source name.
    pub reason: Option<&'static str>,
    /// The difference changes the name (`BE-W001`), not only its spelling.
    pub renamed: bool,
}

/// One source file.
#[derive(Debug, Clone)]
pub(super) struct FileOut {
    pub output_path: String,
    /// Where its types go: `output_path`, except for the entry file.
    types_path: String,
    /// The output file stem.
    pub name: String,
    pub stem: String,
    pub reason: Option<String>,
    pub renamed: bool,
}

#[derive(Debug, Clone)]
struct Child {
    /// Module name.
    name: String,
    /// Value of `#[path]`, when Rust would not find the file by itself.
    path: Option<String>,
}

#[derive(Debug, Default)]
pub struct Layout {
    pub(super) files: BTreeMap<String, FileOut>,
    placed: BTreeMap<SymbolId, Placed>,
    /// Types that are written as an item of their own.
    structs: BTreeSet<SymbolId>,
    /// The declaration that holds the item: of a partial class, one of them.
    home: BTreeMap<SymbolId, SymbolId>,
    /// Output file to the modules it declares.
    declares: BTreeMap<String, Vec<Child>>,
    /// Output file to its module path below `crate`.
    module_path: BTreeMap<String, Vec<String>>,
    /// Output file to the names taken at its top level.
    taken: BTreeMap<String, BTreeSet<String>>,
    handlers: BTreeMap<SymbolId, String>,
    /// The file of the types of the entry file, if it declares any.
    types_path: Option<String>,
    /// Folders that need a `mod.rs`.
    pub(super) mod_files: Vec<String>,
}

fn is_type(kind: SymbolKind) -> bool {
    use SymbolKind::{Class, Enum, Interface, Record, Struct};
    matches!(kind, Class | Record | Struct | Interface | Enum)
}

fn parent_folder(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |(folder, _)| folder)
}

fn file_name(path: &str) -> &str {
    path.rsplit_once('/').map_or(path, |(_, name)| name)
}

fn stem(path: &str) -> &str {
    let name = file_name(path);
    name.rsplit_once('.')
        .map_or(name, |(stem, _)| if stem.is_empty() { name } else { stem })
}

fn join(folder: &str, name: &str) -> String {
    if folder.is_empty() {
        name.to_owned()
    } else {
        format!("{folder}/{name}")
    }
}

/// A `\`, a line break or another control or bidirectional character, which
/// no output file may have in its name, as `_`.
fn usable(name: &str) -> String {
    name.chars()
        .map(|c| match c {
            '\\' | '\u{2028}' | '\u{2029}' | '\u{061c}' | '\u{200e}' | '\u{200f}' => '_',
            '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' => '_',
            c if c.is_control() => '_',
            c => c,
        })
        .collect()
}

/// `base`, or `base_2`, `base_3`, ... : the first that `taken` does not hold.
fn free(base: &str, taken: impl Fn(&str) -> bool) -> String {
    if !taken(bare(base)) {
        return base.to_owned();
    }
    let base = bare(base);
    let mut n = 2;
    loop {
        let name = format!("{base}_{n}");
        if !taken(&name) {
            return name;
        }
        n += 1;
    }
}

/// Takes a name in one scope and says why it differs from the source name.
fn take(scope: &mut BTreeSet<String>, source: &str, base: &str) -> Placed {
    let name = free(base, |n| scope.contains(n));
    scope.insert(bare(&name).to_owned());
    let plain = source.strip_prefix('@').unwrap_or(source);
    let (reason, renamed) = if name != base {
        (Some("another item already has this name"), true)
    } else if bare(&name) != plain {
        (Some("not usable as a Rust identifier"), true)
    } else if name.starts_with("r#") {
        (Some("Rust keyword"), false)
    } else if plain != source {
        (Some("`@` is only C# escaping"), false)
    } else {
        (None, false)
    };
    Placed {
        output_path: String::new(),
        module: Vec::new(),
        name,
        reason,
        renamed,
    }
}

/// Declared in an `#elif`/`#else` branch or an `extension` block (rule 2.16).
pub(super) fn marked(symbol: &Symbol) -> bool {
    symbol
        .modifiers
        .iter()
        .any(|m| m == "#else" || m == "extension")
}

pub(super) fn static_constructor(symbol: &Symbol) -> bool {
    symbol.kind == SymbolKind::Constructor && symbol.modifiers.iter().any(|m| m == "static")
}

/// `Name` of the accessor id `path#Type.Name.get~1`.
pub(super) fn property_name(accessor: &Symbol) -> &str {
    let id = accessor.id.0.rsplit_once('#').map_or("", |(_, name)| name);
    id.rsplit('.').nth(1).unwrap_or(&accessor.name)
}

/// The function name of a route mapping: `map_get_todos_id`.
fn endpoint_name(endpoint: &Symbol) -> String {
    let (call, route) = endpoint
        .name
        .split_once(' ')
        .unwrap_or((&endpoint.name, ""));
    let verb = call
        .strip_prefix("Map")
        .unwrap_or(call)
        .to_ascii_lowercase();
    let prefixes = endpoint.attributes.iter().map(|a| {
        a.strip_prefix("MapGroup(")
            .and_then(|a| a.strip_suffix(')'))
            .unwrap_or(a)
    });
    let words: Vec<&str> = prefixes
        .chain([route])
        .flat_map(|t| t.split(|c: char| !c.is_alphanumeric()))
        .filter(|w| !w.is_empty())
        .collect();
    let tail = if words.is_empty() {
        "root".to_owned()
    } else {
        words.join("_")
    };
    ident(&format!("map_{verb}_{tail}"))
}

/// `Program.cs` nearest to the root.
pub(crate) fn entry_point<'a>(paths: impl Iterator<Item = &'a str>) -> Option<&'a str> {
    paths
        .filter(|p| file_name(p).eq_ignore_ascii_case("Program.cs"))
        .min_by_key(|p| (p.matches('/').count(), *p))
}

/// All declarations of one type: several only for a partial class.
struct Group<'a> {
    name: &'a str,
    /// Path and symbol, the home first.
    declarations: Vec<(&'a str, &'a Symbol)>,
    has_members: bool,
    has_nested: bool,
}

impl Layout {
    /// The layout of a plan. It reads `plan.files` only.
    pub fn new(plan: &Plan) -> Self {
        Self::of(&plan.files)
    }

    pub(super) fn of(files: &[FileIndex]) -> Self {
        let files: BTreeMap<&str, &FileIndex> =
            files.iter().map(|f| (f.path.as_str(), f)).collect();
        let mut layout = Self::default();
        let folders = layout.place_files(&files);
        let groups = groups(&files);
        layout.place_types(&files, &groups);
        layout.place_modules(&folders);
        layout.place_members(&files, &groups);
        layout.name_handlers(&files);
        layout
    }

    // ---- files ----

    /// Returns every output folder below `src`.
    fn place_files(&mut self, files: &BTreeMap<&str, &FileIndex>) -> BTreeSet<String> {
        let chosen = files
            .iter()
            .find(|(_, f)| f.settings.contains_key(MAIN_PROGRAM))
            .map(|(path, _)| *path);
        let entry = chosen.or_else(|| entry_point(files.keys().copied()));
        let sources: Vec<&str> = files
            .keys()
            .copied()
            .filter(|p| Some(*p) != entry)
            .collect();

        // Folders, outermost first. Two that differ only by case are one folder
        // on a Mac, so the second is renamed.
        let mut wanted = BTreeSet::new();
        for path in &sources {
            let mut folder = parent_folder(path);
            while !folder.is_empty() {
                wanted.insert((folder.matches('/').count(), folder));
                folder = parent_folder(folder);
            }
        }
        let mut output: BTreeMap<&str, String> = BTreeMap::from([("", "src".to_owned())]);
        let mut used = BTreeSet::new();
        for (_, folder) in &wanted {
            let above = output[parent_folder(folder)].clone();
            let mut base = usable(file_name(folder));
            // A folder `x.rs` would be in the way of the file `x.rs`.
            if base.to_ascii_lowercase().ends_with(".rs") {
                base = base.replace('.', "_");
            }
            let name = free(&base, |n| used.contains(&join(&above, n).to_lowercase()));
            let path = join(&above, &name);
            used.insert(path.to_lowercase());
            output.insert(folder, path);
        }
        let folders: BTreeSet<String> = output.values().filter(|f| *f != "src").cloned().collect();

        // Output paths without `.rs`, lower case, that are not free.
        let mut used = BTreeSet::from(["src/main".to_owned(), "src/lib".to_owned()]);
        for folder in output.values() {
            for own in OWN_MODULES {
                used.insert(join(folder, own).to_lowercase());
            }
        }
        let mut order: Vec<(u8, &str, String, String)> = sources
            .iter()
            .map(|path| {
                let folder = output[parent_folder(path)].clone();
                let stem = usable(stem(path));
                let base = if stem.eq_ignore_ascii_case("mod") {
                    format!("{stem}_")
                } else {
                    stem.clone()
                };
                // A file named like a folder declares it, so it goes first.
                let rank = u8::from(!folders.contains(&join(&folder, &stem)));
                (rank, *path, folder, base)
            })
            .collect();
        order.sort();
        let mut names = BTreeMap::new();
        for (_, path, folder, base) in &order {
            if used.insert(join(folder, base).to_lowercase()) {
                names.insert(*path, base.clone());
            }
        }
        for (_, path, folder, base) in &order {
            if names.contains_key(path) {
                continue;
            }
            let name = free(base, |n| used.contains(&join(folder, n).to_lowercase()));
            used.insert(join(folder, &name).to_lowercase());
            names.insert(*path, name);
        }

        for (_, path, folder, _) in order {
            let stem = stem(path).to_owned();
            let name = names[path].clone();
            let moved = folder != join("src", parent_folder(path));
            let renamed = name != stem || moved;
            let reason = if name != stem {
                Some("the file name is reserved or taken".to_owned())
            } else if moved {
                Some(format!("folder is written as {folder}"))
            } else {
                None
            };
            let output_path = format!("{folder}/{name}.rs");
            self.files.insert(
                path.to_owned(),
                FileOut {
                    types_path: output_path.clone(),
                    output_path,
                    name,
                    stem,
                    reason,
                    renamed,
                },
            );
        }
        if let Some(path) = entry {
            // Types cannot sit in `main.rs`; a source file or folder of this
            // name keeps it.
            let declares_types = files[path].symbols.iter().any(|s| is_type(s.kind));
            let types_path = if declares_types {
                let name = free("Program_types", |n| {
                    let at = join("src", n).to_lowercase();
                    used.contains(&at) || folders.iter().any(|f| f.to_lowercase() == at)
                });
                let types_path = format!("src/{name}.rs");
                self.types_path = Some(types_path.clone());
                types_path
            } else {
                MAIN.to_owned()
            };
            self.files.insert(
                path.to_owned(),
                FileOut {
                    output_path: MAIN.to_owned(),
                    types_path,
                    name: "main".into(),
                    stem: stem(path).to_owned(),
                    reason: Some("entry point".into()),
                    renamed: false,
                },
            );
        }
        folders
    }

    // ---- types ----

    fn place_types(&mut self, files: &BTreeMap<&str, &FileIndex>, groups: &[Group<'_>]) {
        let mut group_of: BTreeMap<&SymbolId, &Group<'_>> = BTreeMap::new();
        for group in groups {
            let home = &group.declarations[0].1.id;
            for (_, symbol) in &group.declarations {
                self.home.insert(symbol.id.clone(), home.clone());
                group_of.insert(&symbol.id, group);
            }
        }
        for (path, index) in files {
            let out = self.files[*path].clone();
            let mut types: Vec<&Symbol> =
                index.symbols.iter().filter(|s| is_type(s.kind)).collect();
            // Outer types first; the file order within one depth.
            let mut depth: BTreeMap<&SymbolId, usize> = BTreeMap::new();
            for symbol in &types {
                let above = symbol.parent.as_ref().and_then(|p| depth.get(p));
                depth.insert(&symbol.id, above.map_or(0, |d| d + 1));
            }
            types.sort_by_key(|s| depth[&s.id]);

            let mut scopes: BTreeMap<Vec<String>, BTreeSet<String>> = BTreeMap::new();
            // Where the nested types of each type go.
            let mut inner: BTreeMap<&SymbolId, Vec<String>> = BTreeMap::new();
            // One entry per group and module: partial parts share their name.
            let mut seen: BTreeMap<(&SymbolId, Vec<String>), Placed> = BTreeMap::new();
            for symbol in types {
                let group = group_of[&symbol.id];
                let module = symbol
                    .parent
                    .as_ref()
                    .and_then(|p| inner.get(p))
                    .cloned()
                    .unwrap_or_default();
                // `Create` in `Create.cs`: its nested types need no module.
                let file_class = symbol.parent.is_none() && symbol.name == out.stem;
                let module_only = group.has_nested && !group.has_members;
                let key = (&group.declarations[0].1.id, module.clone());
                let mut placed = match seen.get(&key) {
                    Some(first) => Placed {
                        reason: first.reason.or(Some("part of a partial class")),
                        renamed: first.renamed,
                        ..first.clone()
                    },
                    None => {
                        let mut unused = BTreeSet::new();
                        // It needs no name: nothing is written for it.
                        let scope = if file_class && module_only {
                            &mut unused
                        } else {
                            scopes.entry(module.clone()).or_default()
                        };
                        let used = !scope.contains(&symbol.name)
                            && [USED_NAMES, CRATES]
                                .iter()
                                .any(|names| names.contains(&symbol.name.as_str()));
                        if used {
                            scope.insert(symbol.name.clone());
                        }
                        let mut placed = take(scope, &symbol.name, &ident(&symbol.name));
                        if used {
                            placed.reason = Some("the written code uses this name");
                        }
                        placed
                    }
                };
                placed.output_path = out.types_path.clone();
                placed.module = module.clone();
                seen.insert(key, placed.clone());

                let mut below = module.clone();
                if group.has_nested && !file_class {
                    if module_only {
                        below.push(placed.name.clone());
                    } else {
                        let wanted = format!("{}_nested", bare(&placed.name));
                        let scope = scopes.entry(module).or_default();
                        let name = free(&wanted, |n| scope.contains(n));
                        scope.insert(name.clone());
                        below.push(name);
                    }
                }
                inner.insert(&symbol.id, below);
                if !module_only {
                    self.structs.insert(symbol.id.clone());
                }
                self.placed.insert(symbol.id.clone(), placed);
            }
            let top = scopes.remove(&Vec::new()).unwrap_or_default();
            self.taken.insert(out.types_path.clone(), top);
        }
    }

    // ---- modules ----

    fn place_modules(&mut self, folders: &BTreeSet<String>) {
        let mut outputs: BTreeSet<String> =
            self.files.values().map(|f| f.output_path.clone()).collect();
        outputs.extend(self.types_path.clone());
        let mut ordered: Vec<&str> = std::iter::once("src")
            .chain(folders.iter().map(String::as_str))
            .collect();
        ordered.sort_by_key(|f| (f.matches('/').count(), *f));
        let mut folder_module: BTreeMap<&str, Vec<String>> = BTreeMap::new();
        folder_module.insert("src", Vec::new());
        self.module_path.insert(MAIN.into(), Vec::new());

        for folder in ordered {
            let sibling = format!("{folder}.rs");
            let declaring = if folder == "src" {
                MAIN.to_owned()
            } else if outputs.contains(&sibling) {
                sibling
            } else {
                let path = format!("{folder}/mod.rs");
                self.mod_files.push(path.clone());
                path
            };
            let mod_rs = folder == "src" || declaring.ends_with("/mod.rs");

            // Disk name to the file it is and the folder it stands for.
            let mut children: BTreeMap<String, (String, Option<&str>)> = BTreeMap::new();
            for below in folders.iter().filter(|f| parent_folder(f) == folder) {
                let name = file_name(below).to_owned();
                let sibling = format!("{below}.rs");
                let file = if outputs.contains(&sibling) {
                    sibling
                } else {
                    format!("{below}/mod.rs")
                };
                children.insert(name, (file, Some(below)));
            }
            for out in &outputs {
                let name = stem(out);
                if parent_folder(out) == folder && out != MAIN && !children.contains_key(name) {
                    children.insert(name.to_owned(), (out.clone(), None));
                }
            }

            let mut taken = self.taken.get(&declaring).cloned().unwrap_or_default();
            // `main` itself returns a `Result`.
            let own = CRATES.iter().chain(USED_NAMES).chain(&["Result"]);
            taken.extend(own.map(|c| (*c).to_owned()));
            if folder == "src" {
                taken.extend(OWN_MODULES.iter().map(|c| (*c).to_owned()));
            }
            let mut names = BTreeMap::new();
            // Names that are already identifiers keep them.
            for disk in children.keys() {
                let name = ident(disk);
                if bare(&name) == disk && taken.insert(disk.clone()) {
                    names.insert(disk, name);
                }
            }
            for disk in children.keys() {
                if !names.contains_key(disk) {
                    let name = free(&ident(disk), |n| taken.contains(n));
                    taken.insert(bare(&name).to_owned());
                    names.insert(disk, name);
                }
            }

            let mut lower: BTreeMap<String, u32> = BTreeMap::new();
            for disk in children.keys() {
                *lower.entry(disk.to_lowercase()).or_default() += 1;
            }
            let mut declared = Vec::new();
            for (disk, (file, below)) in &children {
                let name = names[disk].clone();
                let needs_path = !mod_rs
                    || bare(&name) != disk
                    || !disk.is_ascii()
                    || lower[&disk.to_lowercase()] > 1
                    || (folder == "src" && matches!(disk.as_str(), "main" | "lib"));
                let from = format!("{}/", parent_folder(&declaring));
                let path = needs_path.then(|| file.strip_prefix(&from).unwrap_or(file).to_owned());
                let mut module = folder_module[folder].clone();
                module.push(name.clone());
                self.module_path.insert(file.clone(), module.clone());
                if let Some(below) = below {
                    folder_module.insert(below, module);
                }
                declared.push(Child { name, path });
            }
            declared.sort_by(|a, b| a.name.cmp(&b.name));
            let top = self.taken.entry(declaring.clone()).or_default();
            top.extend(declared.iter().map(|c| bare(&c.name).to_owned()));
            self.declares.insert(declaring, declared);
        }
        self.mod_files.sort();
    }

    // ---- members ----

    fn place_members(&mut self, files: &BTreeMap<&str, &FileIndex>, groups: &[Group<'_>]) {
        let mut members: BTreeMap<&SymbolId, Vec<&Symbol>> = BTreeMap::new();
        let mut loose: Vec<(&str, &Symbol)> = Vec::new();
        for (path, index) in files {
            let others = index
                .symbols
                .iter()
                .filter(|s| !is_type(s.kind) && s.kind != SymbolKind::Endpoint);
            for symbol in others {
                match &symbol.parent {
                    Some(parent) => members.entry(parent).or_default().push(symbol),
                    None => loose.push((path, symbol)),
                }
            }
        }
        // Statics are items of their module, not of their type: their names are
        // taken among the items there, by output file and inline module.
        let mut items: BTreeMap<(String, Vec<String>), BTreeSet<String>> = BTreeMap::new();
        for placed in self.placed.values() {
            items
                .entry((placed.output_path.clone(), placed.module.clone()))
                .or_default()
                .insert(bare(&placed.name).to_owned());
        }
        // A parameter cannot have the name of a static.
        for (path, index) in files {
            let out = &self.files[*path].types_path;
            for ((file, _), taken) in &mut items {
                if file == out {
                    let params = index.symbols.iter().flat_map(|s| &s.params);
                    taken.extend(params.map(|p| bare(&ident(&p.name)).to_owned()));
                }
            }
        }
        for group in groups {
            let mut all: Vec<(&str, &Symbol, &Symbol)> = Vec::new();
            for (path, owner) in &group.declarations {
                for member in members.get(&owner.id).into_iter().flatten() {
                    all.push((path, owner, member));
                }
            }
            // Accessors are named after their property, so they go last.
            let (accessors, mut all): (Vec<_>, Vec<_>) = all
                .into_iter()
                .partition(|(_, _, m)| m.kind == SymbolKind::Accessor);
            let properties: Vec<(&str, &Symbol)> = all
                .iter()
                .filter(|(_, _, m)| m.kind == SymbolKind::Property)
                .map(|(path, _, m)| (*path, *m))
                .collect();
            // A static constructor is not `new`; the others get it first. What
            // is not compiled gets a name after what is.
            all.sort_by_key(|(_, _, m)| (static_constructor(m), marked(m)));
            // A name the source has wins over an overload's `_2`, so first
            // each name goes to its first owner; the others take what is free.
            let mut claimed = BTreeSet::new();
            let (first, later): (Vec<_>, Vec<_>) = all.into_iter().partition(|(_, _, m)| {
                let constructor = m.kind == SymbolKind::Constructor;
                claimed.insert(if constructor {
                    "new".to_owned()
                } else {
                    bare(&ident(&m.name)).to_owned()
                })
            });
            // The functions the writer adds to the type keep their names.
            let mut scope = BTreeSet::from(["conv_new".to_owned(), "conv_make".to_owned()]);
            for (_, _, m) in first.iter().chain(&later) {
                if matches!(m.kind, SymbolKind::Property | SymbolKind::Field) {
                    let name = ident(&m.name);
                    scope.insert(format!("default_{}", bare(&name)));
                }
            }
            for (_, owner, member) in first.into_iter().chain(later) {
                let constructor = member.kind == SymbolKind::Constructor;
                let source = if constructor { "new" } else { &member.name };
                let base = if constructor {
                    "new".to_owned()
                } else {
                    ident(&member.name)
                };
                if static_constructor(member) {
                    scope.insert("new".to_owned());
                }
                let of_module = member.kind == SymbolKind::Field
                    && member.modifiers.iter().any(|m| m == "static")
                    && !member.modifiers.iter().any(|m| m == "const");
                let taken = if of_module {
                    let at = &self.placed[&owner.id];
                    items
                        .entry((at.output_path.clone(), at.module.clone()))
                        .or_default()
                } else {
                    &mut scope
                };
                let mut placed = take(taken, source, &base);
                if constructor && !placed.renamed {
                    placed.reason = Some("constructor");
                }
                placed.output_path = self.placed[&owner.id].output_path.clone();
                placed.module = self.placed[&owner.id].module.clone();
                self.placed.insert(member.id.clone(), placed);
            }
            // Properties whose name a getter already has.
            let mut getters = BTreeSet::new();
            for (path, owner, accessor) in accessors {
                let inside = |p: &Symbol| {
                    p.span.start_byte <= accessor.span.start_byte
                        && accessor.span.end_byte <= p.span.end_byte
                };
                let property = properties
                    .iter()
                    .find(|(file, p)| *file == path && p.parent == accessor.parent && inside(p))
                    .and_then(|(_, p)| self.placed.get(&p.id))
                    .map(|p| p.name.clone());
                let base = property
                    .clone()
                    .unwrap_or_else(|| ident(property_name(accessor)));
                let setter = accessor.name == "set";
                let mut placed = if setter {
                    let wanted = format!("set_{}", bare(&base));
                    let mut placed = take(&mut scope, &wanted, &wanted);
                    placed.renamed = true;
                    placed
                        .reason
                        .get_or_insert("the setter is a function named set_ and the property");
                    placed
                } else {
                    // The getter shares the name its property holds.
                    let shares = property.is_some() && getters.insert(bare(&base).to_owned());
                    let name = if shares {
                        base.clone()
                    } else {
                        free(&base, |n| scope.contains(n))
                    };
                    scope.insert(bare(&name).to_owned());
                    let renamed = name != base;
                    Placed {
                        output_path: String::new(),
                        module: Vec::new(),
                        reason: Some(if renamed {
                            "another item already has this name"
                        } else {
                            "the getter is a function with the property name"
                        }),
                        renamed,
                        name,
                    }
                };
                placed.output_path = self.placed[&owner.id].output_path.clone();
                placed.module = self.placed[&owner.id].module.clone();
                self.placed.insert(accessor.id.clone(), placed);
            }
        }
        loose.sort_by_key(|(_, s)| marked(s));
        for (path, symbol) in loose {
            let out = self.files[path].output_path.clone();
            let scope = self.taken.entry(out.clone()).or_default();
            if out == MAIN {
                scope.insert("main".to_owned());
            }
            let mut placed = take(scope, &symbol.name, &ident(&symbol.name));
            placed.output_path = out;
            self.placed.insert(symbol.id.clone(), placed);
        }
    }

    fn name_handlers(&mut self, files: &BTreeMap<&str, &FileIndex>) {
        let mut taken = BTreeSet::from(["route_conv_conflict".to_owned()]);
        for index in files.values() {
            let methods = index
                .symbols
                .iter()
                .filter(|s| s.kind == SymbolKind::Method);
            for symbol in methods {
                let Some(class) = symbol.parent.as_ref().and_then(|p| self.placed.get(p)) else {
                    continue;
                };
                let method = &self.placed[&symbol.id];
                let base = format!("route_{}_{}", bare(&class.name), bare(&method.name));
                let name = free(&base, |n| taken.contains(n));
                taken.insert(name.clone());
                self.handlers.insert(symbol.id.clone(), name);
            }
        }
        let mut endpoints: Vec<&Symbol> = files
            .values()
            .flat_map(|index| &index.symbols)
            .filter(|s| s.kind == SymbolKind::Endpoint)
            .collect();
        endpoints.sort_by_key(|s| marked(s));
        for symbol in endpoints {
            let name = free(&endpoint_name(symbol), |n| taken.contains(n));
            taken.insert(name.clone());
            self.handlers.insert(symbol.id.clone(), name.clone());
            let placed = Placed {
                output_path: ROUTES.to_owned(),
                module: Vec::new(),
                name,
                reason: Some("a route mapping has no name; made from its verb and route"),
                renamed: false,
            };
            self.placed.insert(symbol.id.clone(), placed);
        }
    }

    // ---- questions ----

    /// `src/Program_types.rs`, for the types the entry file declares. A symbol
    /// says where it goes with `placed`, not with `output_path`.
    pub fn types_path(&self) -> Option<&str> {
        self.types_path.as_deref()
    }

    /// The output file made from a source file.
    pub fn output_path(&self, source_path: &str) -> Option<&str> {
        self.files.get(source_path).map(|f| f.output_path.as_str())
    }

    /// Output name, file and inline module of a symbol.
    pub fn placed(&self, symbol: &SymbolId) -> Option<&Placed> {
        self.placed.get(symbol)
    }

    /// False for a class that is only a module around its nested types, and
    /// for symbols that are not types.
    pub fn writes_struct(&self, symbol: &SymbolId) -> bool {
        self.structs.contains(symbol)
    }

    /// The `pub mod` lines an output file must have (rule 2.2). `scaffold`
    /// writes those of `main.rs` and `mod.rs`; a source file that stands next
    /// to the folder of its name needs them from its writer.
    pub fn mod_lines(&self, output_path: &str) -> String {
        let parent = self
            .module_path
            .get(output_path)
            .and_then(|m| m.last())
            .map(|m| bare(m));
        let mut text = String::new();
        for child in self.declares.get(output_path).into_iter().flatten() {
            if let Some(allow) = allow_lint(&child.name) {
                text.push_str(allow);
            }
            if parent == Some(bare(&child.name)) {
                text.push_str("#[allow(clippy::module_inception)]\n");
            }
            if let Some(path) = &child.path {
                text.push_str(&format!("#[path = {path:?}]\n"));
            }
            text.push_str(&format!("pub mod {};\n", child.name));
        }
        text
    }

    fn crate_path(&self, symbol: &SymbolId) -> Option<String> {
        let placed = self.placed.get(symbol)?;
        let file = self.module_path.get(&placed.output_path)?;
        let mut path = String::from("crate");
        for part in file.iter().chain(&placed.module).chain([&placed.name]) {
            path.push_str("::");
            path.push_str(part);
        }
        Some(path)
    }

    /// Full path of a type, at its home declaration (for a partial class the
    /// file that holds the `struct`; the other parts write `impl <path>`).
    pub fn type_path(&self, symbol: &SymbolId) -> Option<String> {
        self.crate_path(self.home.get(symbol).unwrap_or(symbol))
    }

    /// True for the declaration that writes the `struct` or `enum` itself.
    pub fn is_home(&self, symbol: &SymbolId) -> bool {
        self.home.get(symbol) == Some(symbol)
    }

    /// The `use` lines of `from_output` for these types (rule 2.2). A type of
    /// the file itself, a short name the file already has and a short name
    /// that two types share get none: write `type_path` at each use.
    pub fn uses(&self, from_output: &str, types: &[SymbolId]) -> Vec<String> {
        let mut by_name: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        for symbol in types {
            let home = self.home.get(symbol).unwrap_or(symbol);
            let (Some(placed), Some(path)) = (self.placed.get(home), self.crate_path(home)) else {
                continue;
            };
            // Also a shared name when one of the two needs no `use`.
            let local = placed.output_path == from_output && placed.module.is_empty();
            by_name
                .entry(bare(&placed.name).to_owned())
                .or_default()
                .insert(if local { String::new() } else { path });
        }
        let taken = self.taken.get(from_output);
        let mut lines: Vec<String> = by_name
            .into_iter()
            .filter(|(name, paths)| paths.len() == 1 && !taken.is_some_and(|t| t.contains(name)))
            .flat_map(|(_, paths)| paths)
            .filter(|path| !path.is_empty())
            .map(|path| format!("use {path};"))
            .collect();
        lines.sort();
        lines
    }

    /// `route_{Class}_{Method}` (rule 2.13) or, of a route mapping,
    /// `map_{verb}_{route}` (rule 2.15); unique in the project.
    pub fn handler_name(&self, method: &SymbolId) -> Option<&str> {
        self.handlers.get(method).map(String::as_str)
    }
}

/// Every type of the project, partial declarations of one type together.
fn groups<'a>(files: &BTreeMap<&'a str, &'a FileIndex>) -> Vec<Group<'a>> {
    let mut groups: Vec<Group<'a>> = Vec::new();
    // Namespace, qualified name and number of type parameters.
    let mut partial: BTreeMap<(&str, &str, usize), usize> = BTreeMap::new();
    let mut at: BTreeMap<&SymbolId, usize> = BTreeMap::new();
    for (path, index) in files {
        for symbol in &index.symbols {
            let above = symbol.parent.as_ref().and_then(|p| at.get(p)).copied();
            if !is_type(symbol.kind) {
                if let Some(group) = above {
                    groups[group].has_members = true;
                }
                continue;
            }
            if let Some(group) = above {
                groups[group].has_nested = true;
            }
            let qualified = symbol.id.0.rsplit_once('#').map_or("", |(_, n)| n);
            let qualified = qualified.rsplit_once('~').map_or(qualified, |(n, _)| n);
            let key = (
                symbol.namespace.as_str(),
                qualified,
                symbol.type_params.len(),
            );
            let is_partial = symbol.modifiers.iter().any(|m| m == "partial");
            let group = match partial.get(&key).filter(|_| is_partial) {
                Some(group) => *group,
                None => {
                    groups.push(Group {
                        name: &symbol.name,
                        declarations: Vec::new(),
                        has_members: false,
                        has_nested: false,
                    });
                    if is_partial {
                        partial.insert(key, groups.len() - 1);
                    }
                    groups.len() - 1
                }
            };
            groups[group].declarations.push((path, symbol));
            at.insert(&symbol.id, group);
        }
    }
    for group in &mut groups {
        // The file with the class name comes first, else the first by path.
        let name = group.name;
        group
            .declarations
            .sort_by_key(|(path, _)| stem(path) != name);
    }
    groups
}
