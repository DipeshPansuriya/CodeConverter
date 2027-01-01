//! What happens to each TypeScript file: carried over with small changes, or
//! replaced by a named stub. The class bodies are the project's own code; only
//! decorators, the Angular import paths and secret-looking values change.

use std::collections::{BTreeMap, BTreeSet};

use oxc_ast::AstKind;
use oxc_ast::ast::*;
use oxc_ast_visit::Visit;
use oxc_span::{GetSpan, Span};

use crate::source::{Item, Sources, key, prop, text_of, type_name};

/// What each Angular module gives in the runtime, and the runtime file.
const MODULES: [(&str, &str, &str); 8] = [
    ("@rx-angular/template/let", "rx-let", "RxLet"),
    (
        "@angular/core",
        "core",
        "signal computed effect untracked input output model EventEmitter InjectionToken \
         Injector inject runInInjectionContext DestroyRef ChangeDetectorRef SimpleChange \
         SimpleChanges Signal WritableSignal InputSignal ModelSignal OnInit OnDestroy OnChanges \
         AfterViewInit PipeTransform ApplicationConfig Provider provideAppInitializer \
         provideZonelessChangeDetection provideZoneChangeDetection ChangeDetectionStrategy \
         ViewEncapsulation TemplateRef ViewContainerRef EmbeddedViewRef SecurityContext \
         Component Directive Injectable Pipe Input Output Inject NgModule",
    ),
    (
        "@angular/core/rxjs-interop",
        "rxjs-interop",
        "takeUntilDestroyed toSignal",
    ),
    (
        "@angular/common",
        "common",
        "CommonModule AsyncPipe NgClass NgStyle NgIf NgFor NgForOf NgSwitch NgSwitchCase \
         NgSwitchDefault DatePipe DecimalPipe PercentPipe CurrencyPipe JsonPipe SlicePipe \
         UpperCasePipe LowerCasePipe TitleCasePipe KeyValuePipe NgTemplateOutlet",
    ),
    (
        "@angular/common/http",
        "http",
        "HttpClient HttpParams HttpHeaders HttpErrorResponse HttpResponse HttpRequest \
         HttpInterceptorFn HttpHandlerFn HttpEvent withInterceptors withFetch provideHttpClient \
         HttpClientModule",
    ),
    (
        "@angular/router",
        "router",
        "Route Routes Params ParamMap ActivatedRoute ActivatedRouteSnapshot Router UrlTree \
         RouterOutlet RouterLink RouterLinkActive RouterModule provideRouter",
    ),
    (
        "@angular/forms",
        "forms",
        "AbstractControl FormControl FormGroup UntypedFormGroup UntypedFormControl Validators \
         ValidatorFn ValidationErrors FormsModule ReactiveFormsModule",
    ),
    (
        "@angular/platform-browser",
        "platform",
        "bootstrapApplication DomSanitizer",
    ),
];

/// Packages that only work inside Angular.
const BOUND: [&str; 12] = [
    "@angular/",
    "@rx-angular/",
    "@ngrx/",
    "@ngxs/",
    "@ng-",
    "ng-",
    "ngx-",
    "primeng",
    "@analogjs/",
    "@ngneat/",
    "zone.js",
    "@angular-",
];

pub(crate) fn angular_bound(package: &str) -> bool {
    BOUND.iter().any(|b| package.starts_with(b))
}

pub(crate) fn package_of(specifier: &str) -> String {
    let parts = if specifier.starts_with('@') { 2 } else { 1 };
    specifier
        .split('/')
        .take(parts)
        .collect::<Vec<_>>()
        .join("/")
}

const SHAPES: [&str; 8] = [
    "eyJ",
    "sk-",
    "ghp_",
    "github_pat_",
    "AKIA",
    "AIza",
    "xoxb-",
    "-----BEGIN",
];

/// A value that looks like a key or token by its own shape.
fn secret_shape(value: &str) -> bool {
    value.split_whitespace().any(|w| {
        w.len() >= 20
            && SHAPES.iter().any(|s| w.starts_with(s))
            && (!w.starts_with("eyJ") || w.contains('.'))
    })
}

/// Replaces values of a secret shape in any text that goes to the output.
/// Returns the lines they were on.
pub(crate) fn redact_text(text: &str) -> (String, Vec<u32>) {
    let mut lines = Vec::new();
    let mut out = String::with_capacity(text.len());
    for (n, line) in text.split_inclusive('\n').enumerate() {
        let mut line = line.to_owned();
        let words: Vec<String> = line
            .split(|c: char| c.is_whitespace() || "\"'`<>=;,()".contains(c))
            .filter(|w| secret_shape(w))
            .map(str::to_owned)
            .collect();
        for word in words {
            line = line.replace(&word, "REMOVED");
            lines.push(n as u32 + 1);
        }
        if without_connection_secret(&mut line) {
            lines.push(n as u32 + 1);
        }
        out.push_str(&line);
    }
    (out, lines)
}

#[derive(Default)]
struct Secrets<'a> {
    found: Vec<&'a StringLiteral<'a>>,
}

impl<'a> Secrets<'a> {
    fn named(&mut self, name: &str, value: Option<&'a Expression<'a>>) {
        if let Some(Expression::StringLiteral(s)) = value.map(Expression::get_inner_expression)
            && secret_value(name, &s.value.display().to_string())
        {
            self.found.push(s);
        }
    }
}

/// A value under a name that says it is secret. An address is not one, and a
/// sentence under `password` or `token` is a message to the user.
pub(crate) fn secret_value(name: &str, value: &str) -> bool {
    let name = name.to_ascii_lowercase().replace(['_', '-'], "");
    let key = ["secret", "apikey", "privatekey", "accountkey", "accesskey"]
        .iter()
        .any(|n| name.contains(n));
    let word = ["token", "password", "passwd"]
        .iter()
        .any(|n| name.contains(n));
    value.len() >= 8
        && !["http://", "https://", "/", "./"]
            .iter()
            .any(|p| value.starts_with(p))
        && (key || (word && value.len() >= 12 && !value.contains(' ')) || phrase(&name, value))
}

/// A pass phrase: spaces in a value under a name that ends in the word
/// `password`. A sentence that names it or ends like one is a message.
fn phrase(name: &str, value: &str) -> bool {
    let lower = value.to_ascii_lowercase();
    ["password", "passwd", "passphrase"]
        .iter()
        .any(|n| name.ends_with(n))
        && value.contains(' ')
        && !["password", "passwd", "passphrase"]
            .iter()
            .any(|n| lower.contains(n))
        && !value.trim_end().ends_with(['.', '!', '?', ':', '\u{2026}'])
}

/// `Password=...` inside a connection string.
fn without_connection_secret(line: &mut String) -> bool {
    let lower = line.to_ascii_lowercase();
    let connection = [
        "server=",
        "host=",
        "data source=",
        "accountname=",
        "user id=",
        "uid=",
        "endpoint=",
    ]
    .iter()
    .any(|k| lower.contains(k));
    if !connection || !lower.contains(';') {
        return false;
    }
    for key in ["password=", "pwd=", "accountkey=", "sharedaccesskey="] {
        let Some(start) = lower.find(key).map(|i| i + key.len()) else {
            continue;
        };
        let end = line[start..]
            .find([';', '"', '\'', '`'])
            .map_or(line.len(), |i| start + i);
        if end > start && !line[start..].starts_with(['$', '{']) && &line[start..end] != "REMOVED" {
            line.replace_range(start..end, "REMOVED");
            return true;
        }
    }
    false
}

impl<'a> Visit<'a> for Secrets<'a> {
    fn enter_node(&mut self, kind: AstKind<'a>) {
        match kind {
            AstKind::VariableDeclarator(d) => {
                if let BindingPattern::BindingIdentifier(id) = &d.id {
                    self.named(&id.name, d.init.as_ref());
                }
            }
            AstKind::ObjectProperty(p) => {
                if let Some(name) = key(&p.key) {
                    self.named(&name, Some(&p.value));
                }
            }
            AstKind::PropertyDefinition(p) => {
                if let Some(name) = key(&p.key) {
                    self.named(&name, p.value.as_ref());
                }
            }
            AstKind::StringLiteral(s) if secret_shape(&s.value.display().to_string()) => {
                self.found.push(s);
            }
            _ => {}
        }
    }
}

#[derive(Clone)]
pub(crate) struct Decorated<'a> {
    pub file: usize,
    pub name: &'a str,
    /// `Component`, `Directive`, `Pipe`, `Injectable` or `NgModule`.
    pub kind: &'a str,
    pub class: &'a Class<'a>,
    pub meta: Option<&'a ObjectExpression<'a>>,
}

pub(crate) fn decorated<'a>(src: &Sources<'a>) -> Vec<Decorated<'a>> {
    let mut all = Vec::new();
    for (file, f) in src.files.iter().enumerate() {
        for (&name, item) in &f.items {
            let Item::Class(class) = *item else { continue };
            for d in &class.decorators {
                let Expression::CallExpression(call) = &d.expression else {
                    continue;
                };
                let Expression::Identifier(kind) = &call.callee else {
                    continue;
                };
                let kind = kind.name.as_str();
                let angular = f
                    .imported_from(kind)
                    .is_some_and(|from| from == "@angular/core");
                if !angular {
                    continue;
                }
                let meta = match call.arguments.first().and_then(Argument::as_expression) {
                    Some(Expression::ObjectExpression(o)) => Some(&**o),
                    _ => None,
                };
                all.push(Decorated {
                    file,
                    name,
                    kind,
                    class,
                    meta,
                });
            }
        }
    }
    all
}

struct Imports<'a> {
    /// (specifier with its quotes, value, imported names, a default or `*`)
    all: Vec<(Span, &'a str, Vec<String>, bool)>,
}

impl<'a> Visit<'a> for Imports<'a> {
    fn enter_node(&mut self, kind: AstKind<'a>) {
        match kind {
            AstKind::ImportDeclaration(i) => {
                let (mut names, mut whole) = (Vec::new(), false);
                for s in i.specifiers.iter().flatten() {
                    match s {
                        ImportDeclarationSpecifier::ImportSpecifier(s) => {
                            names.push(s.imported.name().to_string());
                        }
                        _ => whole = true,
                    }
                }
                self.all.push((
                    i.source.span,
                    i.source.value.as_str().unwrap_or_default(),
                    names,
                    whole,
                ));
            }
            AstKind::ImportExpression(i) => {
                if let Expression::StringLiteral(s) = &i.source {
                    self.all.push((
                        s.span,
                        s.value.as_str().unwrap_or_default(),
                        Vec::new(),
                        false,
                    ));
                }
            }
            AstKind::ExportFromDeclaration(e) => {
                self.all.push((
                    e.source.span,
                    e.source.value.as_str().unwrap_or_default(),
                    Vec::new(),
                    false,
                ));
            }
            AstKind::ExportAllDeclaration(e) => {
                self.all.push((
                    e.source.span,
                    e.source.value.as_str().unwrap_or_default(),
                    Vec::new(),
                    false,
                ));
            }
            _ => {}
        }
    }
}

fn imports<'a>(src: &Sources<'a>, file: usize) -> Imports<'a> {
    let mut found = Imports { all: Vec::new() };
    for s in src.files[file].statements {
        found.visit_statement(s);
    }
    found
}

fn decorator_name<'a>(d: &'a Decorator<'a>) -> Option<&'a str> {
    let e = match &d.expression {
        Expression::CallExpression(c) => &c.callee,
        other => other,
    };
    match e {
        Expression::Identifier(i) => Some(i.name.as_str()),
        _ => None,
    }
}

/// The constructor arguments as the expressions that ask for them.
fn deps(class: &Class<'_>) -> Result<Vec<String>, String> {
    let mut all = Vec::new();
    for element in &class.body.body {
        let ClassElement::MethodDefinition(m) = element else {
            continue;
        };
        if m.kind != MethodDefinitionKind::Constructor {
            continue;
        }
        for p in &m.value.params.items {
            let token = p.decorators.iter().find_map(|d| match &d.expression {
                Expression::CallExpression(c) if decorator_name(d) == Some("Inject") => c
                    .arguments
                    .first()
                    .and_then(Argument::as_expression)
                    .and_then(|e| match e {
                        Expression::Identifier(i) => Some(i.name.as_str()),
                        _ => None,
                    }),
                _ => None,
            });
            if p.decorators
                .iter()
                .any(|d| decorator_name(d) != Some("Inject"))
            {
                return Err("a constructor argument has a decorator that is not supported".into());
            }
            let named = token.or_else(|| {
                p.type_annotation
                    .as_ref()
                    .and_then(|t| type_name(&t.type_annotation))
            });
            match named {
                Some(name) => all.push(name.to_owned()),
                None => return Err("a constructor argument has no class to ask for".into()),
            }
        }
    }
    Ok(all)
}

const KEYS: [(&str, &str); 4] = [
    (
        "Component",
        "selector templateUrl template styleUrls styleUrl styles imports changeDetection \
         standalone providers encapsulation exportAs preserveWhitespaces schemas",
    ),
    ("Pipe", "name standalone pure"),
    ("Injectable", "providedIn useFactory"),
    ("Directive", "selector standalone providers"),
];

/// Why a decorated class cannot be carried over.
fn refused(d: &Decorated<'_>) -> Option<String> {
    let name = d.name;
    if d.kind == "NgModule" {
        return Some(format!("{name}: NgModules are not converted"));
    }
    let known = KEYS.iter().find(|k| k.0 == d.kind)?.1;
    for p in d.meta.map(|m| &m.properties).into_iter().flatten() {
        let ObjectPropertyKind::ObjectProperty(p) = p else {
            return Some(format!("{name}: its decorator is built at run time"));
        };
        let k = key(&p.key).unwrap_or_default();
        if !known.split_whitespace().any(|x| x == k) {
            return Some(format!("{name}: \"{k}\" in its decorator is not supported"));
        }
    }
    if let Some(e) = d.meta.and_then(|m| prop(m, "encapsulation"))
        && let Expression::StaticMemberExpression(m) = e
        && m.property.name == "ShadowDom"
    {
        return Some(format!("{name}: shadow DOM styles are not supported"));
    }
    if d.meta
        .and_then(|m| prop(m, "pure"))
        .is_some_and(|e| matches!(e, Expression::BooleanLiteral(b) if !b.value))
    {
        return Some(format!("{name}: an impure pipe is not supported"));
    }
    for element in &d.class.body.body {
        let decorators = match element {
            ClassElement::PropertyDefinition(p) => &p.decorators,
            ClassElement::MethodDefinition(m) => &m.decorators,
            _ => continue,
        };
        for dec in decorators {
            if !matches!(decorator_name(dec), Some("Input" | "Output")) {
                return Some(format!(
                    "{name}: the decorator {} is not supported",
                    decorator_name(dec).unwrap_or("?")
                ));
            }
        }
    }
    deps(d.class).err().map(|why| format!("{name}: {why}"))
}

/// Why each file that cannot be carried over is a stub.
pub(crate) fn stubs(
    src: &Sources<'_>,
    all: &[Decorated<'_>],
    packages: &BTreeSet<String>,
) -> BTreeMap<usize, String> {
    let mut out = BTreeMap::new();
    for file in 0..src.files.len() {
        if src.files[file].broken {
            out.insert(file, "the file has errors".to_owned());
            continue;
        }
        // Marking a value as trusted would switch the cleaning off.
        if src.files[file].text.contains("bypassSecurityTrust") {
            out.insert(
                file,
                "it marks a value as trusted (bypassSecurityTrust)".to_owned(),
            );
            continue;
        }
        let why = imports(src, file)
            .all
            .iter()
            .find_map(|(_, from, names, whole)| {
                if from.starts_with('.') {
                    return src
                        .module(file, from)
                        .is_none()
                        .then(|| format!("it imports {from}, which is not a TypeScript file"));
                }
                if let Some((_, _, given)) = MODULES.iter().find(|m| m.0 == *from) {
                    if *whole {
                        return Some(format!("all of {from} is imported at once"));
                    }
                    return names
                        .iter()
                        .find(|n| !given.split_whitespace().any(|g| g == n.as_str()))
                        .map(|n| format!("`{n}` of {from} is not supported"));
                }
                let package = package_of(from);
                (angular_bound(&package) || !packages.contains(&package))
                    .then(|| format!("it imports {from}, which is not supported"))
            })
            .or_else(|| all.iter().filter(|d| d.file == file).find_map(refused));
        if let Some(why) = why {
            out.insert(file, why);
        }
    }
    out
}

/// The files each file imports.
pub(crate) fn imported(src: &Sources<'_>, file: usize) -> Vec<usize> {
    imports(src, file)
        .all
        .iter()
        .filter_map(|(_, from, ..)| src.module(file, from))
        .collect()
}

/// `from` as seen by the folder of `path`; both are output paths.
pub(crate) fn relative(path: &str, to: &str) -> String {
    let mut folder: Vec<&str> = path.split('/').collect();
    folder.pop();
    let target: Vec<&str> = to.split('/').collect();
    let same = folder
        .iter()
        .zip(&target)
        .take_while(|(a, b)| a == b)
        .count()
        .min(target.len() - 1);
    let up = folder.len() - same;
    let start = if up == 0 {
        "./".to_owned()
    } else {
        "../".repeat(up)
    };
    format!("{start}{}", target[same..].join("/"))
}

/// The stub of a file: the same names, each failing loudly when used.
pub(crate) fn stub(src: &Sources<'_>, file: usize, why: &str, runtime: &str) -> String {
    let f = &src.files[file];
    let mut out = format!(
        "// NOT CONVERTED: {}\n// The original is {}.\n/* eslint-disable */\nimport {{ notConverted }} from '{runtime}/stub';\n",
        why.replace('\n', " "),
        f.path
    );
    let mut values = BTreeSet::new();
    let mut types = BTreeSet::new();
    let mut default = false;
    for statement in f.statements {
        match statement {
            Statement::ExportDeclaration(e) => match &e.declaration {
                Declaration::ClassDeclaration(c) => {
                    if let Some(id) = &c.id {
                        values.insert(id.name.to_string());
                        types.insert(id.name.to_string());
                    }
                }
                Declaration::FunctionDeclaration(g) => {
                    values.extend(g.id.iter().map(|i| i.name.to_string()));
                }
                Declaration::VariableDeclaration(v) => {
                    for d in &v.declarations {
                        if let BindingPattern::BindingIdentifier(id) = &d.id {
                            values.insert(id.name.to_string());
                        }
                    }
                }
                Declaration::TSInterfaceDeclaration(i) => {
                    types.insert(i.id.name.to_string());
                }
                Declaration::TSTypeAliasDeclaration(t) => {
                    types.insert(t.id.name.to_string());
                }
                Declaration::TSEnumDeclaration(t) => {
                    values.insert(t.id.name.to_string());
                    types.insert(t.id.name.to_string());
                }
                _ => {}
            },
            Statement::ExportDefaultDeclaration(_) => default = true,
            _ => {}
        }
    }
    for name in &values {
        out.push_str(&format!(
            "export const {name}: any = notConverted('{name}');\n"
        ));
    }
    for name in &types {
        out.push_str(&format!("export type {name}<_A = any, _B = any> = any;\n"));
    }
    if default {
        let name = f.default_name.unwrap_or("default");
        out.push_str(&format!(
            "const fallback: any = notConverted('{name}');\nexport default fallback;\n"
        ));
    }
    if values.is_empty() && types.is_empty() && !default {
        out.push_str("export {};\n");
    }
    out
}

/// What the view of a component needs in its registration.
#[derive(Default)]
pub(crate) struct View {
    pub file: Option<String>,
    pub selector: String,
    pub scope: Option<String>,
}

pub(crate) struct Carried {
    pub text: String,
    /// Lines of values that were not copied.
    pub secrets: Vec<u32>,
    pub bad_packages: BTreeSet<String>,
}

fn quoted(text: &str) -> String {
    serde_json::to_string(text).unwrap_or_default()
}

fn member_map(class: &Class<'_>) -> (Vec<String>, Vec<String>) {
    let (mut inputs, mut outputs) = (Vec::new(), Vec::new());
    for element in &class.body.body {
        let (name, decorators) = match element {
            ClassElement::PropertyDefinition(p) => (key(&p.key), &p.decorators),
            ClassElement::MethodDefinition(m) => (key(&m.key), &m.decorators),
            _ => continue,
        };
        let Some(name) = name else { continue };
        for d in decorators {
            let argument = match &d.expression {
                Expression::CallExpression(c) => {
                    c.arguments.first().and_then(Argument::as_expression)
                }
                _ => None,
            };
            let options = match argument {
                Some(Expression::ObjectExpression(o)) => Some(o),
                _ => None,
            };
            let public = argument
                .and_then(text_of)
                .or_else(|| options.and_then(|o| prop(o, "alias")).and_then(text_of))
                .unwrap_or_else(|| name.clone());
            match decorator_name(d) {
                Some("Input") => {
                    let mut entry = format!("{}: {{ name: {}", quoted(&public), quoted(&name));
                    // The function is written in the class's own file.
                    if let Some(t) = options.and_then(|o| prop(o, "transform")) {
                        entry.push_str(&format!(
                            ", transform: \u{1}{}:{}\u{1}",
                            t.span().start,
                            t.span().end
                        ));
                    }
                    entry.push_str(" }");
                    inputs.push(entry);
                }
                Some("Output") => outputs.push(format!("{}: {}", quoted(&public), quoted(&name))),
                _ => {}
            }
        }
    }
    (inputs, outputs)
}

/// The file with its decorators taken out, the runtime imported instead of
/// Angular, and each class registered after its own code.
pub(crate) fn carry(
    src: &Sources<'_>,
    file: usize,
    all: &[Decorated<'_>],
    views: &BTreeMap<(usize, String), View>,
    closed: &[(Span, String)],
    out_path: &str,
    runtime_folder: &str,
) -> Carried {
    let f = &src.files[file];
    let runtime = relative(out_path, runtime_folder);
    let mut edits: Vec<(u32, u32, String)> = Vec::new();
    for (span, from, ..) in imports(src, file).all {
        if let Some(m) = MODULES.iter().find(|m| m.0 == from) {
            edits.push((span.start, span.end, format!("'{runtime}/{}'", m.1)));
        }
    }
    for (span, text) in closed {
        edits.push((span.start, span.end, text.clone()));
    }
    let mut secrets = Secrets::default();
    for s in f.statements {
        secrets.visit_statement(s);
    }
    let mut lines = Vec::new();
    for s in secrets.found {
        if !edits.iter().any(|e| e.0 == s.span.start) {
            edits.push((s.span.start, s.span.end, "''".to_owned()));
            lines.push(f.line(s.span.start));
        }
    }
    let piece = |span: Span| f.text[span.start as usize..span.end as usize].to_owned();
    let mut after = String::new();
    let mut header = String::new();
    for d in all.iter().filter(|d| d.file == file) {
        let class = d.class;
        let mut remove = |span: Span| edits.push((span.start, span.end, String::new()));
        class.decorators.iter().for_each(|x| remove(x.span));
        for element in &class.body.body {
            match element {
                ClassElement::PropertyDefinition(p) => {
                    p.decorators.iter().for_each(|x| remove(x.span))
                }
                ClassElement::MethodDefinition(m) => {
                    m.decorators.iter().for_each(|x| remove(x.span));
                    for p in &m.value.params.items {
                        p.decorators.iter().for_each(|x| remove(x.span));
                    }
                }
                _ => {}
            }
        }
        let meta = |name: &str| d.meta.and_then(|m| prop(m, name));
        let mut fields = vec![format!("kind: '{}'", d.kind.to_ascii_lowercase())];
        let wanted = deps(class).unwrap_or_default();
        if !wanted.is_empty() {
            fields.push(format!("deps: () => [{}]", wanted.join(", ")));
        }
        if let Some(providers) = meta("providers") {
            fields.push(format!("providers: {}", piece(providers.span())));
        }
        if let Some(to) = meta("providedIn").and_then(text_of) {
            fields.push(format!("providedIn: {}", quoted(&to)));
        }
        if let Some(factory) = meta("useFactory") {
            fields.push(format!("factory: {}", piece(factory.span())));
        }
        if let Some(view) = views.get(&(file, d.name.to_owned())) {
            fields.push(format!("selector: {}", quoted(&view.selector)));
            if let Some(module) = &view.file {
                header.push_str(&format!(
                    "import {{ view as {}View }} from '{module}';\n",
                    d.name
                ));
                fields.push(format!("view: {}View", d.name));
            } else {
                header.push_str(&format!(
                    "import {{ notConvertedView }} from '{runtime}/view';\n"
                ));
                fields.push(format!(
                    "view: notConvertedView('the template of {}')",
                    d.name
                ));
            }
            if let Some(scope) = &view.scope {
                fields.push(format!("scope: '{scope}'"));
            }
        }
        let (inputs, outputs) = member_map(class);
        if !inputs.is_empty() {
            let mut list = inputs.join(", ");
            // Put the text of each transform where its place was noted.
            while let Some(a) = list.find('\u{1}') {
                let Some(b) = list[a + 1..].find('\u{1}').map(|b| a + 1 + b) else {
                    break;
                };
                let mut ends = list[a + 1..b]
                    .split(':')
                    .filter_map(|n| n.parse::<u32>().ok());
                let span = Span::new(ends.next().unwrap_or(0), ends.next().unwrap_or(0));
                list.replace_range(a..=b, &piece(span));
            }
            fields.push(format!("inputs: {{ {list} }}"));
        }
        if !outputs.is_empty() {
            fields.push(format!("outputs: {{ {} }}", outputs.join(", ")));
        }
        after.push_str(&format!(
            "\nɵdefine({}, {{ {} }});\n",
            d.name,
            fields.join(", ")
        ));
    }
    edits.sort_by_key(|e| (e.0, e.1));
    let mut text = String::new();
    let mut at = 0usize;
    for (start, end, new) in edits {
        if (start as usize) < at {
            continue;
        }
        text.push_str(&f.text[at..start as usize]);
        text.push_str(&new);
        at = end as usize;
    }
    text.push_str(&f.text[at..]);
    if !after.is_empty() {
        header.push_str(&format!("import {{ ɵdefine }} from '{runtime}/core';\n"));
        text = format!("{header}{text}{after}");
    }
    let (text, shaped) = redact_text(&text);
    lines.extend(shaped);
    Carried {
        text,
        secrets: lines,
        bad_packages: imports(src, file)
            .all
            .iter()
            .filter(|i| !i.1.starts_with('.') && !i.1.starts_with("@angular/"))
            .map(|i| package_of(i.1))
            .collect(),
    }
}
