//! What a written type name means where two types share it (row 3039): the C#
//! order of namespaces, aliases and `using` lines, over the projects the file's
//! project references. The repository classes, the mapping reader and the type
//! lookup all ask here, so that they agree.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

/// The setting of every file: a [`Seen`] table.
pub(crate) const NAMES: &str = "names";

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub(crate) struct Seen {
    /// The project of each source file, an index into `sees` and `globals`.
    of: BTreeMap<String, usize>,
    /// Each project's own index and all it references, directly or not.
    sees: Vec<BTreeSet<usize>>,
    /// The global usings of each project, without `global`.
    globals: Vec<Vec<String>>,
}

/// One declaration of a name.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Decl<'a> {
    pub namespace: &'a str,
    /// Within the namespace: `Item`, or `Outer.Item`.
    pub name: &'a str,
    pub file: &'a str,
}

impl Decl<'_> {
    pub fn full(&self) -> String {
        match self.namespace {
            "" => self.name.to_owned(),
            space => format!("{space}.{}", self.name),
        }
    }
}

/// The `using` lines of a file, as `using X;` without the keyword. A global one
/// is left to [`Seen`].
pub(crate) fn usings(text: &str) -> Vec<String> {
    text.lines()
        .filter_map(|line| {
            let line = line.trim().trim_start_matches('\u{feff}');
            let rest = line.strip_prefix("using ")?;
            let (rest, _) = rest.split_once(';')?;
            (!rest.contains('(')).then(|| rest.trim().to_owned())
        })
        .collect()
}

fn folder(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |(f, _)| f)
}

/// `..\Core\Core.csproj` as seen from the folder of the project that writes it.
fn joined(from: &str, path: &str) -> String {
    let mut parts: Vec<&str> = from.split('/').filter(|p| !p.is_empty()).collect();
    for part in path.split(['/', '\\']) {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            part => parts.push(part),
        }
    }
    parts.join("/")
}

/// The values of `attribute` on every `<tag ..>` of an MSBuild file.
fn elements<'t>(text: &'t str, tag: &str) -> Vec<&'t str> {
    let open = format!("<{tag} ");
    text.split(&open)
        .skip(1)
        .filter_map(|rest| rest.split_once('>').map(|(inside, _)| inside))
        .collect()
}

fn attribute<'t>(element: &'t str, name: &str) -> Option<&'t str> {
    let (_, rest) = element.split_once(&format!("{name}=\""))?;
    Some(rest.split_once('"')?.0)
}

impl Seen {
    /// Over every C# file and project file of `project`.
    pub fn of_project(project: &conv_core::model::Project) -> Self {
        let of = |wanted: &[&str]| -> Vec<(&str, &str)> {
            let files = project.files.iter();
            files
                .filter(|f| wanted.iter().any(|w| f.path.ends_with(w)))
                .map(|f| (f.path.as_str(), f.text.as_str()))
                .collect()
        };
        Self::of(&of(&[".cs"]), &of(&[".csproj", "Directory.Build.props"]))
    }

    /// `files` are (path, text) of the C# sources, `projects` of every
    /// `.csproj` and `Directory.Build.props`.
    pub fn of(files: &[(&str, &str)], projects: &[(&str, &str)]) -> Self {
        let homes: Vec<(&str, &str)> = projects
            .iter()
            .copied()
            .filter(|(path, _)| path.ends_with(".csproj"))
            .collect();
        // One more for the files that no project file holds.
        let outside = homes.len();
        let mut of = BTreeMap::new();
        for (path, _) in files {
            let home = homes
                .iter()
                .enumerate()
                .filter(|(_, (p, _))| {
                    folder(p).is_empty() || path.starts_with(&format!("{}/", folder(p)))
                })
                .max_by_key(|(_, (p, _))| folder(p).len())
                .map_or(outside, |(at, _)| at);
            of.insert((*path).to_owned(), home);
        }
        let direct: Vec<Vec<usize>> = homes
            .iter()
            .map(|(path, text)| {
                elements(text, "ProjectReference")
                    .into_iter()
                    .filter_map(|e| attribute(e, "Include"))
                    .map(|to| joined(folder(path), to))
                    .filter_map(|to| homes.iter().position(|(p, _)| *p == to))
                    .collect()
            })
            .collect();
        let mut sees: Vec<BTreeSet<usize>> = (0..homes.len())
            .map(|at| {
                let mut all = BTreeSet::new();
                let mut work = vec![at];
                while let Some(next) = work.pop() {
                    if all.insert(next) {
                        work.extend(&direct[next]);
                    }
                }
                all
            })
            .collect();
        sees.push((0..=outside).collect());
        let mut globals = vec![Vec::new(); outside + 1];
        for (path, text) in files {
            let Some(at) = of.get(*path) else { continue };
            for line in text.lines() {
                let line = line.trim().trim_start_matches('\u{feff}');
                if let Some(rest) = line.strip_prefix("global using ")
                    && let Some((rest, _)) = rest.split_once(';')
                {
                    globals[*at].push(rest.trim().to_owned());
                }
            }
        }
        for (path, text) in projects {
            for element in elements(text, "Using") {
                let Some(include) = attribute(element, "Include") else {
                    continue;
                };
                let line = match attribute(element, "Alias") {
                    Some(alias) => format!("{alias} = {include}"),
                    None if attribute(element, "Static") == Some("True") => {
                        format!("static {include}")
                    }
                    None => include.to_owned(),
                };
                for (at, (home, _)) in homes.iter().enumerate() {
                    // A project's own, and what a props file above gives it.
                    let above = path.ends_with(".props")
                        && (folder(path).is_empty()
                            || home.starts_with(&format!("{}/", folder(path))));
                    if home == path || above {
                        globals[at].push(line.clone());
                    }
                }
            }
        }
        Self { of, sees, globals }
    }

    /// Whether a type declared in `declared` can be named in `file`. Unknown
    /// files are seen: the choice then stays open, and open is refused.
    pub fn sees(&self, file: &str, declared: &str) -> bool {
        match (self.of.get(file), self.of.get(declared)) {
            (Some(from), Some(to)) => self.sees.get(*from).is_none_or(|s| s.contains(to)),
            _ => true,
        }
    }

    pub fn globals(&self, file: &str) -> &[String] {
        self.of
            .get(file)
            .and_then(|at| self.globals.get(*at))
            .map_or(&[], Vec::as_slice)
    }

    /// What `written` means in `file` under `namespace`, with `imports` the
    /// usings of that file and the global ones. `of` gives the declarations of
    /// a short name. More than one answer is a name that stays refused; `None`,
    /// a name no rule here reaches. Nested types of an enclosing class are the
    /// caller's to try first.
    pub fn meant<'d, T>(
        &self,
        written: &str,
        file: &str,
        namespace: &str,
        imports: &[&str],
        of: &dyn Fn(&str) -> Vec<(Decl<'d>, T)>,
    ) -> Option<Vec<T>> {
        let written = written.strip_prefix("global::").unwrap_or(written);
        let short = |name: &str| name.rsplit('.').next().unwrap_or(name).to_owned();
        let found = |name: &str, wanted: &dyn Fn(&Decl<'_>) -> bool| {
            let found: Vec<T> = of(&short(name))
                .into_iter()
                .filter(|(d, _)| self.sees(file, d.file) && wanted(d))
                .map(|(_, t)| t)
                .collect();
            (!found.is_empty()).then_some(found)
        };
        // The file's namespace and those around it, then the global one.
        let mut space = namespace;
        while !space.is_empty() {
            let full = format!("{space}.{written}");
            if let Some(found) = found(written, &|d| d.full() == full) {
                return Some(found);
            }
            space = space.rsplit_once('.').map_or("", |(above, _)| above);
        }
        if let Some(found) = found(written, &|d| d.full() == written) {
            return Some(found);
        }
        let (first, rest) = written.split_at(written.find('.').unwrap_or(written.len()));
        let alias = imports.iter().find_map(|i| {
            let (alias, target) = i.split_once('=')?;
            (alias.trim() == first).then(|| format!("{}{rest}", target.trim()))
        });
        // A `using` inside a namespace block may be relative to it, and the
        // lines do not say where each stands: every reading is tried, and two
        // that hit stay two.
        let around: Vec<&str> =
            std::iter::successors(Some(namespace).filter(|n| !n.is_empty()), |n| {
                n.rsplit_once('.').map(|(above, _)| above)
            })
            .collect();
        let under = |named: &str, full: &str| {
            named == full
                || around
                    .iter()
                    .any(|space| named.strip_prefix(space) == Some(&format!(".{full}")))
        };
        if let Some(target) = alias {
            // An alias says it all: nothing else is tried.
            let target = target
                .strip_prefix("global::")
                .unwrap_or(&target)
                .to_owned();
            return Some(found(&target, &|d| under(&d.full(), &target)).unwrap_or_default());
        }
        found(written, &|d| {
            imports.iter().any(|i| match i.strip_prefix("static ") {
                Some(class) => under(&d.full(), &format!("{class}.{written}")),
                None => d.name == written && under(d.namespace, i),
            })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PROJECTS: [(&str, &str); 4] = [
        (
            "Core/Core.csproj",
            r#"<Project><ItemGroup><ProjectReference Include="..\Shared\Shared.csproj" /></ItemGroup></Project>"#,
        ),
        ("Shared/Shared.csproj", "<Project />"),
        (
            "Web/Web.csproj",
            r#"<Project><ItemGroup><ProjectReference Include="..\Core\Core.csproj" /></ItemGroup></Project>"#,
        ),
        ("Other/Other.csproj", "<Project />"),
    ];

    /// `Item` in Core, Shared and Other; `file` asks for it.
    fn meant(file: &str, namespace: &str, text: &str, more: &str, name: &str) -> Vec<String> {
        let files = [
            (file, text),
            ("Core/Item.cs", ""),
            ("Shared/Item.cs", ""),
            ("Other/Item.cs", ""),
            ("Web/Globals.cs", more),
        ];
        let seen = Seen::of(&files, &PROJECTS);
        let mut imports = usings(text);
        imports.extend(seen.globals(file).iter().cloned());
        let imports: Vec<&str> = imports.iter().map(String::as_str).collect();
        seen.meant(name, file, namespace, &imports, &|short| {
            [
                ("Core.Model", "Core/Item.cs"),
                ("Shared.Model", "Shared/Item.cs"),
                ("Other.Model", "Other/Item.cs"),
            ]
            .into_iter()
            .filter(|_| short == "Item")
            .map(|(namespace, file)| {
                let d = Decl {
                    namespace,
                    name: "Item",
                    file,
                };
                (d, d.full())
            })
            .collect()
        })
        .unwrap_or_default()
    }

    #[test]
    fn the_using_lines_and_the_namespace_choose() {
        let one = |ns: &str, text: &str| meant("Web/A.cs", ns, text, "", "Item");
        assert_eq!(one("Web", "using Core.Model;\n"), ["Core.Model.Item"]);
        assert_eq!(one("Web", "using Shared.Model;\n"), ["Shared.Model.Item"]);
        // The namespace around wins over a `using`.
        assert_eq!(
            one("Core.Model.Inner", "using Shared.Model;\n"),
            ["Core.Model.Item"]
        );
        assert_eq!(one("Web", ""), Vec::<String>::new());
    }

    #[test]
    fn a_project_that_is_not_referenced_is_not_seen() {
        let text = "using Core.Model;\nusing Other.Model;\n";
        assert_eq!(
            meant("Web/A.cs", "Web", text, "", "Item"),
            ["Core.Model.Item"]
        );
        let qualified = meant("Web/A.cs", "Web", "", "", "Other.Model.Item");
        assert_eq!(qualified, Vec::<String>::new());
    }

    #[test]
    fn an_alias_and_global_usings_count() {
        let text = "using Item = Shared.Model.Item;\nusing Core.Model;\n";
        assert_eq!(
            meant("Web/A.cs", "Web", text, "", "Item"),
            ["Shared.Model.Item"]
        );
        let global = "global using Core.Model;\n";
        assert_eq!(
            meant("Web/A.cs", "Web", "", global, "Item"),
            ["Core.Model.Item"]
        );
        // Another project's global usings do not.
        assert_eq!(
            meant("Core/A.cs", "Core", "", global, "Item"),
            Vec::<String>::new()
        );
    }

    /// Row 3043 (N1): `namespace Core { using Model; }` means `Core.Model`,
    /// also beside a root `Model`.
    #[test]
    fn a_relative_using_is_not_taken_for_the_root_one() {
        let text = "namespace Core.Api\n{\n    using Model;\n}\n";
        let seen = Seen::of(&[("A.cs", text)], &[]);
        for (written, using) in [("Order", "Model"), ("O", "O = Model.Order")] {
            let found = seen.meant(written, "A.cs", "Core.Api", &[using], &|short| {
                ["Model", "Core.Model"]
                    .into_iter()
                    .filter(|_| short == "Order")
                    .map(|namespace| {
                        let d = Decl {
                            namespace,
                            name: "Order",
                            file: "B.cs",
                        };
                        (d, d.full())
                    })
                    .collect()
            });
            assert_eq!(
                found.unwrap_or_default(),
                ["Model.Order", "Core.Model.Order"],
                "{written}"
            );
        }
        assert_eq!(usings(text), ["Model"]);
    }

    #[test]
    fn two_that_both_apply_stay_two() {
        let text = "using Core.Model;\nusing Shared.Model;\n";
        assert_eq!(
            meant("Web/A.cs", "Web", text, "", "Item"),
            ["Core.Model.Item", "Shared.Model.Item"]
        );
    }
}
