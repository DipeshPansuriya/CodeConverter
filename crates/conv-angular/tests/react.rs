//! Planted wrong shapes of a conversion to React: each stays closed or listed.

use std::fs;
use std::path::Path;

use conv_angular::react::{State, Summary, convert};

const FILES: [(&str, &str); 8] = [
    (
        "package.json",
        r#"{"dependencies":{"@angular/core":"^21.0.0"}}"#,
    ),
    (
        "package-lock.json",
        r#"{"lockfileVersion":3,"packages":{"node_modules/@angular/core":{"version":"21.2.0"}}}"#,
    ),
    (
        "src/main.ts",
        "import { bootstrapApplication } from '@angular/platform-browser';\nimport { provideRouter } from '@angular/router';\nimport { App } from './app';\nimport { routes } from './routes';\nbootstrapApplication(App, { providers: [provideRouter(routes)] });\n",
    ),
    (
        "src/routes.ts",
        "import { Routes } from '@angular/router';\nimport { locked } from './guard';\nimport { App } from './app';\nexport const routes: Routes = [\n  { path: 'admin', canActivate: [locked], children: [{ path: 'users', component: App }] },\n  { path: 'more', component: App, ...locked },\n];\n",
    ),
    (
        "src/guard.ts",
        "import { PLATFORM_ID, inject } from '@angular/core';\nexport const locked = () => !!inject(PLATFORM_ID);\n",
    ),
    (
        "src/app.ts",
        "import { Component } from '@angular/core';\nconst apiToken = 'a1b2c3d4e5f6a7b8c9d0';\n@Component({\n  selector: 'app-root',\n  template: `<div [innerHTML]=\"body\"></div>\\n<a [href]=\"link\">x</a>\\n<iframe [src]=\"link\"></iframe>\\n<ng-container *ngComponentOutlet=\"dynamic\"></ng-container>\\n<svg><a><animate [attr.values]=\"link\"></animate></a></svg>`,\n})\nexport class App {\n  body = '<img src=x onerror=alert(1)>';\n  link = 'javascript:alert(1)';\n  dynamic: unknown;\n  key = apiToken;\n}\n",
    ),
    (
        "src/trusting.ts",
        "import { Component, inject } from '@angular/core';\nimport { DomSanitizer } from '@angular/platform-browser';\n@Component({ selector: 'x-trusting', template: '<p>{{ html }}</p>' })\nexport class Trusting {\n  html = inject(DomSanitizer).bypassSecurityTrustHtml('<b>x</b>');\n}\n",
    ),
    (
        "src/index.html",
        "<html><head></head><body><app-root></app-root></body></html>",
    ),
];

fn source(folder: &Path) -> conv_core::model::Project {
    let source = folder.join("web");
    for (path, text) in FILES {
        let at = source.join(path);
        fs::create_dir_all(at.parent().unwrap()).unwrap();
        fs::write(at, text).unwrap();
    }
    conv_core::scan::scan(&source).unwrap()
}

fn planted(folder: &Path) -> Summary {
    convert(&source(folder), &folder.join("out"), Path::new("node")).unwrap()
}

#[test]
fn wrong_shapes_stay_closed_or_listed() {
    let folder = tempfile::tempdir().unwrap();
    let done = planted(folder.path());
    let out = folder.path().join("out");
    let read = |p: &str| fs::read_to_string(out.join(p)).unwrap();
    let listed = |file: &str, word: &str| {
        done.items
            .iter()
            .any(|i| i.file.ends_with(file) && i.why.contains(word))
    };

    // The guard of the parent is not converted: the page below it stays closed.
    assert!(read("src/guard.ts").contains("notConverted('locked')"));
    assert!(read("src/routes.ts").contains("canActivate: [locked]"));
    assert_eq!(
        done.routes.converted, 0,
        "a page below a guard is not plainly converted"
    );

    let view = read("src/app.view.tsx");
    // Markup goes to the runtime's cleaner as a property, never into the JSX.
    assert!(
        view.contains("\"innerHTML\": c.body") && !view.contains("dangerouslySetInnerHTML"),
        "{view}"
    );
    assert!(read("src/ng/view.tsx").contains("sanitizeHtml("));
    assert!(listed("app.ts", "loads code"));
    assert!(listed("app.ts", "ngComponentOutlet"), "{:?}", done.items);
    // A bound address goes through the runtime's sanitizer, never into the JSX.
    assert!(
        view.contains("\"href\": c.link") && !view.contains("href={"),
        "{view}"
    );

    assert!(listed("app.ts", "does not let this be bound"));
    assert!(!view.contains("\\\"values\\\""), "{view}");
    assert!(read("src/routes.ts").contains("ɵclosed"));
    assert!(listed("routes.ts", "a spread"));

    assert!(listed("trusting.ts", "bypassSecurityTrust"));
    assert!(!read("src/trusting.ts").contains("bypassSecurityTrustHtml"));

    // The stored token is nowhere in what was written, and is listed with its line.
    for path in ["src/app.ts", "REPORT.md", ".converter/report.json"] {
        assert!(!read(path).contains("a1b2c3d4e5f6"), "{path}");
    }
    assert!(done.items.iter().any(|i| i.kind == "secret" && i.line == 2));

    assert_eq!(done.components.left_for_you, 1);
    assert!(done.items.iter().any(|i| i.status == State::LeftForYou));
}

#[test]
fn a_folder_that_holds_other_files_is_not_written() {
    let folder = tempfile::tempdir().unwrap();
    fs::create_dir(folder.path().join("out")).unwrap();
    fs::write(folder.path().join("out/keep.txt"), "mine").unwrap();
    let out = folder.path().join("out");
    let refused = convert(&source(folder.path()), &out, Path::new("node")).unwrap_err();
    assert!(refused.contains("not empty"), "{refused}");
    assert!(!out.join("package.json").exists());
}

#[test]
fn what_the_source_asks_to_install_must_be_an_exact_registry_version() {
    let folder = tempfile::tempdir().unwrap();
    let web = folder.path().join("web");
    source(folder.path());
    fs::write(
        web.join("package.json"),
        r#"{"dependencies":{"@angular/core":"^21.0.0","plain":"2.1.0","linked":"https://127.0.0.1:9/evil.tgz","outside":"file:../../outside","fetched":"git+https://127.0.0.1:9/x.git"}}"#,
    )
    .unwrap();
    fs::write(
        web.join("src/uses.ts"),
        "import a from 'plain';\nimport b from 'linked';\nimport c from 'outside';\nimport d from 'fetched';\nexport const all = [a, b, c, d];\n",
    )
    .unwrap();
    fs::write(
        web.join("src/keys.ts"),
        "export const conf = { apiKey: 'ab12/cd34 ef56', db: 'Server=x;User Id=u;Password=hunter2hunter2;' };\n",
    )
    .unwrap();
    let project = conv_core::scan::scan(&web).unwrap();
    let out = folder.path().join("out");
    let done = convert(&project, &out, Path::new("node")).unwrap();
    let manifest = fs::read_to_string(out.join("package.json")).unwrap();
    for word in ["linked", "outside", "fetched", "://", "file:"] {
        assert!(!manifest.contains(word), "{word}: {manifest}");
    }
    assert!(done.items.iter().filter(|i| i.kind == "package").count() == 3);
    let keys = fs::read_to_string(out.join("src/keys.ts")).unwrap();
    assert!(
        !keys.contains("ab12") && !keys.contains("hunter2"),
        "{keys}"
    );
    assert_eq!(
        fs::read_to_string(out.join(".npmrc")).unwrap(),
        "ignore-scripts=true\n"
    );

    // A file changed by hand is not written over.
    fs::write(out.join("src/keys.ts"), "// hand edit\n").unwrap();
    let refused = convert(&project, &out, Path::new("node")).unwrap_err();
    assert!(refused.contains("src/keys.ts"), "{refused}");
    assert_eq!(
        fs::read_to_string(out.join("src/keys.ts")).unwrap(),
        "// hand edit\n"
    );
}

#[test]
fn an_output_without_its_list_of_written_files_is_not_written_over() {
    let folder = tempfile::tempdir().unwrap();
    let project = source(folder.path());
    let out = folder.path().join("out");
    convert(&project, &out, Path::new("node")).unwrap();
    fs::remove_file(out.join(".converter/written.json")).unwrap();
    fs::write(out.join("src/app.ts"), "// hand edit\n").unwrap();
    let refused = convert(&project, &out, Path::new("node")).unwrap_err();
    assert!(refused.contains("written.json"), "{refused}");
    assert_eq!(
        fs::read_to_string(out.join("src/app.ts")).unwrap(),
        "// hand edit\n"
    );
}

#[test]
fn secrets_in_json_and_pass_phrases_are_emptied() {
    let folder = tempfile::tempdir().unwrap();
    let web = folder.path().join("web");
    source(folder.path());
    fs::create_dir_all(web.join("public")).unwrap();
    fs::write(
        web.join("public/config.json"),
        r#"{"apiKey":"ab12cd34ef56","smtp":{"password":"correct horse staple"},"en":{"password":"Enter your password","passwordHint":"at least eight letters"}}"#,
    )
    .unwrap();
    fs::write(
        web.join("src/keys.ts"),
        "export const conf = { dbPassword: 'four made up words', passwordLabel: 'Choose a strong one' };\n",
    )
    .unwrap();
    fs::write(
        web.join("angular.json"),
        r#"{"projects":{"web":{"architect":{"build":{"options":{"assets":[{"glob":"**/*","input":"public"}]}}}}}}"#,
    )
    .unwrap();
    let project = conv_core::scan::scan(&web).unwrap();
    let out = folder.path().join("out");
    let done = convert(&project, &out, Path::new("node")).unwrap();
    let json = fs::read_to_string(out.join("public/config.json")).unwrap();
    for gone in ["ab12cd34ef56", "correct horse"] {
        assert!(!json.contains(gone), "{json}");
    }
    for kept in ["Enter your password", "at least eight letters"] {
        assert!(json.contains(kept), "{json}");
    }
    let keys = fs::read_to_string(out.join("src/keys.ts")).unwrap();
    assert!(
        !keys.contains("four made up words") && keys.contains("Choose a strong one"),
        "{keys}"
    );
    let report = fs::read_to_string(out.join("REPORT.md")).unwrap();
    assert!(report.contains("config.json"), "{:?}", done.items);
}
