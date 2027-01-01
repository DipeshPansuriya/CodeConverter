//! Which functions are not API code (rows 2991): those the project proves are
//! never behind an address, and those the new program does by itself because
//! the converter read them. An unsure one is left out, and stays API code.

use std::collections::{BTreeMap, BTreeSet};

use conv_core::model::{Apart, FileIndex, Group, Project, Symbol, SymbolId, SymbolKind};

use super::path::Application;
use crate::csharp::data;
use crate::csharp::detect::{self, CsProj, Projects};

const BROWSER: &str = "its project is an app that runs in the user's browser";
const ASPIRE: &str = "its project only starts the app on a developer's computer (Aspire host)";
const TESTS: &str = "its project holds tests";
const PAGE: &str = "it is part of a web page: its class builds on the framework's page classes";
const SET_UP: &str = "start-up set-up that was read in full";
const MAPPING: &str = "database mapping that was read without doubt";

/// The framework's page classes, each with the namespace that has it.
const PAGES: &[(&str, &str)] = &[
    ("PageModel", "Microsoft.AspNetCore.Mvc.RazorPages"),
    ("ViewComponent", "Microsoft.AspNetCore.Mvc"),
    ("TagHelper", "Microsoft.AspNetCore.Razor.TagHelpers"),
    ("ComponentBase", "Microsoft.AspNetCore.Components"),
    ("LayoutComponentBase", "Microsoft.AspNetCore.Components"),
];

pub(in crate::csharp) fn apart(project: &Project, files: &[FileIndex]) -> Vec<Apart> {
    let projects = projects(project);
    let types = Types::of(files);
    let set_up = set_up(project, files);
    let mapping = mapping(project, files, &types);
    let mut found = Vec::new();
    for file in files {
        conv_core::stop::point();
        let whole = detect::owner(&projects, &file.path).and_then(by_project);
        for symbol in &file.symbols {
            if !is_code(symbol) {
                continue;
            }
            let proven = whole
                .or_else(|| types.page(symbol).then_some(PAGE))
                .map(|why| (Group::NotApi, why))
                .or_else(|| {
                    set_up
                        .contains(&symbol.id)
                        .then_some((Group::TakenOver, SET_UP))
                })
                .or_else(|| {
                    mapping
                        .contains(&symbol.id)
                        .then_some((Group::TakenOver, MAPPING))
                });
            if let Some((group, why)) = proven {
                found.push(Apart {
                    symbol: symbol.id.clone(),
                    group,
                    why: why.to_owned(),
                });
            }
        }
    }
    found
}

fn is_code(symbol: &Symbol) -> bool {
    matches!(
        symbol.kind,
        SymbolKind::Constructor
            | SymbolKind::Method
            | SymbolKind::Function
            | SymbolKind::Accessor
            | SymbolKind::Property
            | SymbolKind::Field
            | SymbolKind::Endpoint
    )
}

/// The projects by folder, as [`detect::detect`] orders them.
fn projects(project: &Project) -> Projects<'_> {
    let mut projects: Projects<'_> = BTreeMap::new();
    for file in &project.files {
        if detect::extension(&file.path) == "csproj" && !detect::is_build_output(&file.path) {
            let read = detect::read_project(file);
            let folder = detect::folder(&file.path);
            projects.entry(folder).or_default().push(read);
        }
    }
    for shared in projects.values_mut() {
        shared.sort_by_key(|p| (p.test, p.web.is_none()));
    }
    projects
}

/// What the project file alone proves of every function under it.
fn by_project(owner: &CsProj<'_>) -> Option<&'static str> {
    if owner.browser {
        Some(BROWSER)
    } else if owner.aspire {
        Some(ASPIRE)
    } else if owner.test {
        Some(TESTS)
    } else {
        None
    }
}

/// The types of the project by name, to follow a chain of base classes.
struct Types<'a> {
    by_id: BTreeMap<&'a SymbolId, (&'a FileIndex, &'a Symbol)>,
    by_name: BTreeMap<&'a str, Vec<(&'a FileIndex, &'a Symbol)>>,
    /// Namespaces imported for every file.
    global: BTreeSet<&'a str>,
}

impl<'a> Types<'a> {
    fn of(files: &'a [FileIndex]) -> Self {
        let mut types = Self {
            by_id: BTreeMap::new(),
            by_name: BTreeMap::new(),
            global: BTreeSet::new(),
        };
        for file in files {
            types.global.extend(
                file.imports
                    .iter()
                    .filter_map(|i| i.strip_prefix("global ")),
            );
            for symbol in &file.symbols {
                types.by_id.insert(&symbol.id, (file, symbol));
                if matches!(
                    symbol.kind,
                    SymbolKind::Class | SymbolKind::Record | SymbolKind::Interface
                ) {
                    let named = types.by_name.entry(&symbol.name).or_default();
                    named.push((file, symbol));
                }
            }
        }
        types
    }

    /// Whether `symbol` stands in a class that is a web page.
    fn page(&self, symbol: &Symbol) -> bool {
        let mut at = symbol.parent.as_ref();
        while let Some((file, owner)) = at.and_then(|id| self.by_id.get(id)) {
            if self.builds_on_a_page(file, owner, 0) {
                return true;
            }
            at = owner.parent.as_ref();
        }
        false
    }

    fn builds_on_a_page(&self, file: &FileIndex, class: &Symbol, depth: u8) -> bool {
        class.bases.iter().any(|base| {
            let written = base.split(['<', '(']).next().unwrap_or(base).trim();
            let (path, name) = written.rsplit_once('.').unwrap_or(("", written));
            match self.by_name.get(name) {
                // A class of the project: follow its own bases.
                Some(own) => {
                    depth < 8
                        && own
                            .iter()
                            .all(|(f, c)| self.builds_on_a_page(f, c, depth + 1))
                }
                None => PAGES.iter().any(|(page, namespace)| {
                    *page == name
                        && (path.ends_with(namespace)
                            || self.global.contains(namespace)
                            || file.imports.iter().any(|i| i == namespace))
                }),
            }
        })
    }
}

/// The set-up methods the converter read in full, by what it kept of them.
fn set_up(project: &Project, files: &[FileIndex]) -> BTreeSet<SymbolId> {
    let application: Option<Application> = files
        .iter()
        .find_map(|f| f.settings.get(super::AROUND))
        .and_then(|json| serde_json::from_str(json).ok());
    let Some(setup) = application.map(|a| a.setup) else {
        return BTreeSet::new();
    };
    // Login that is read and not converted is not taken over.
    let login = |symbol: &Symbol, path: &str| {
        let text = project.files.iter().find(|f| f.path == path);
        let written = text
            .and_then(|f| f.text.get(symbol.span.start_byte..symbol.span.end_byte))
            .unwrap_or("Authentication");
        setup.jwt.is_none()
            && ["Authentication", "Jwt", "Identity"]
                .iter()
                .any(|word| written.contains(word))
    };
    let methods = files.iter().flat_map(|f| {
        let of = f.symbols.iter().filter(|s| s.kind == SymbolKind::Method);
        of.map(move |s| (f.path.as_str(), s))
    });
    methods
        .filter(|(path, s)| {
            (setup.services.contains(&s.name) || setup.pipeline.contains(&s.name))
                && !login(s, path)
        })
        .map(|(_, s)| s.id.clone())
        .collect()
}

/// `Configure` and `OnModelCreating` of entities the model holds without doubt.
/// A query filter is read and may still be refused: it does not count.
fn mapping(project: &Project, files: &[FileIndex], types: &Types<'_>) -> BTreeSet<SymbolId> {
    let model = data::of_project(project);
    let mut found = BTreeSet::new();
    if model.database().is_none() {
        return found;
    }
    let sure = |wanted: &dyn Fn(&data::Entity) -> bool| {
        let mut entities = model.entities.iter().filter(|e| wanted(e)).peekable();
        entities.peek().is_some() && entities.all(|e| e.certain() && e.filters.is_empty())
    };
    for symbol in files.iter().flat_map(|f| &f.symbols) {
        let owner = symbol.parent.as_ref().and_then(|id| types.by_id.get(id));
        let Some((_, owner)) = owner.filter(|_| symbol.kind == SymbolKind::Method) else {
            continue;
        };
        let read = match symbol.name.as_str() {
            "OnModelCreating" => sure(&|e| e.context == owner.name),
            "Configure" => owner.bases.iter().any(|base| {
                base.split_once("IEntityTypeConfiguration<")
                    .and_then(|(_, rest)| rest.strip_suffix('>'))
                    .map(|t| t.rsplit('.').next().unwrap_or(t).trim())
                    .is_some_and(|class| sure(&|e| e.class == class))
            }),
            _ => false,
        };
        if read {
            found.insert(symbol.id.clone());
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use conv_core::convert::Converter;
    use conv_core::model::{Group, Project, SourceFile};

    use crate::csharp::CSharp;

    /// Every function that is not API code, with its group.
    fn apart(files: &[(&str, &str)]) -> Vec<(String, Group)> {
        let project = Project {
            root: PathBuf::from("/x"),
            files: files.iter().map(|(p, t)| SourceFile::new(*p, *t)).collect(),
            skipped: Vec::new(),
        };
        let mut settings = CSharp.settings(&project);
        let indexes: Vec<_> = project
            .files
            .iter()
            .filter(|f| f.path.ends_with(".cs"))
            .map(|f| {
                let mut index = CSharp.index(f).value;
                index.settings = settings.remove(&f.path).unwrap_or_default();
                index
            })
            .collect();
        let found = CSharp.apart(&project, &indexes);
        found
            .into_iter()
            .map(|a| {
                let name = a.symbol.0.rsplit_once('~').map_or("", |(n, _)| n);
                (
                    name.rsplit_once('#').map_or("", |(_, n)| n).to_owned(),
                    a.group,
                )
            })
            .collect()
    }

    const WEB: &str = "<Project Sdk=\"Microsoft.NET.Sdk.Web\">\n</Project>";
    const LIBRARY: &str = "<Project Sdk=\"Microsoft.NET.Sdk\">\n</Project>";

    #[test]
    fn a_browser_app_an_aspire_host_and_tests_are_proven_by_their_project_file() {
        let found = apart(&[
            ("Api/Api.csproj", WEB),
            (
                "Api/A.cs",
                "public class A { public int One() { return 1; } }",
            ),
            (
                "Ui/Ui.csproj",
                "<Project Sdk=\"Microsoft.NET.Sdk.BlazorWebAssembly\"></Project>",
            ),
            (
                "Ui/B.cs",
                "public class B { public int Two() { return 2; } }",
            ),
            (
                "Host/Host.csproj",
                "<Project Sdk=\"Aspire.AppHost.Sdk/9.0.0\"></Project>",
            ),
            (
                "Host/C.cs",
                "public class C { public int Three() { return 3; } }",
            ),
            // A folder's name proves nothing.
            ("Client/Client.csproj", LIBRARY),
            (
                "Client/D.cs",
                "public class D { public int Four() { return 4; } }",
            ),
        ]);
        assert_eq!(
            found,
            [
                ("B.Two".to_owned(), Group::NotApi),
                ("C.Three".to_owned(), Group::NotApi),
            ]
        );
    }

    #[test]
    fn a_page_is_proven_by_its_base_class() {
        let page = "using Microsoft.AspNetCore.Mvc.RazorPages;\n\
                    public class BasePage : PageModel { public void A() { } }\n\
                    public class Index : BasePage { public void OnGet() { } }\n";
        let own = "public class PageModel { }\n\
                   public class Other : PageModel { public void B() { } }\n";
        let found = apart(&[("Api.csproj", WEB), ("Pages.cs", page)]);
        let names: Vec<&str> = found.iter().map(|(n, _)| n.as_str()).collect();
        assert_eq!(names, ["BasePage.A", "Index.OnGet"]);
        // A class of the project with that name is not the framework's.
        assert_eq!(apart(&[("Api.csproj", WEB), ("Own.cs", own)]), []);
    }

    #[test]
    fn set_up_is_taken_over_only_where_it_was_read() {
        let program = "using Microsoft.AspNetCore.Builder;\n\
            var builder = WebApplication.CreateBuilder(args);\n\
            builder.Services.AddRead();\n\
            builder.Services.AddOther();\n\
            var app = builder.Build();\n\
            app.Run();\n";
        let setup = "using Microsoft.Extensions.DependencyInjection;\n\
            public static class Setup {\n\
              public static void AddRead(this IServiceCollection services) { services.AddHttpContextAccessor(); }\n\
              public static void AddOther(this IServiceCollection services) { services.AddSomethingUnknown(); }\n\
            }\n\
            public class Other { }\n";
        let found = apart(&[
            ("Api.csproj", WEB),
            ("Program.cs", program),
            ("Setup.cs", setup),
        ]);
        assert_eq!(found, [("Setup.AddRead".to_owned(), Group::TakenOver)]);
    }

    #[test]
    fn ef_configuration_is_taken_over_only_for_an_entity_read_without_doubt() {
        let context = "using Microsoft.EntityFrameworkCore;\n\
            public class Item { public int Id { get; set; } public string Name { get; set; } }\n\
            public class Odd { public int Id { get; set; } }\n\
            public class Db : DbContext {\n\
              public DbSet<Item> Items { get; set; }\n\
              public DbSet<Odd> Odds { get; set; }\n\
              protected override void OnModelCreating(ModelBuilder builder) {\n\
                builder.ApplyConfiguration(new ItemConfig());\n\
                builder.ApplyConfiguration(new OddConfig());\n\
              }\n\
            }\n\
            public class ItemConfig : IEntityTypeConfiguration<Item> {\n\
              public void Configure(EntityTypeBuilder<Item> b) { b.Property(x => x.Name).HasMaxLength(10); }\n\
            }\n\
            public class OddConfig : IEntityTypeConfiguration<Odd> {\n\
              public void Configure(EntityTypeBuilder<Odd> b) { b.SomethingNew(); }\n\
            }\n";
        let program = "builder.Services.AddDbContext<Db>(o => o.UseSqlite(\"x\"));\n";
        let found = apart(&[
            ("Api.csproj", WEB),
            ("Db.cs", context),
            ("Program.cs", program),
        ]);
        assert_eq!(
            found,
            [("ItemConfig.Configure".to_owned(), Group::TakenOver)]
        );
    }
}
