//! The reach walk (row 2925): what the code of one address can touch in C#.
//! It decides whether an address may open to people who are not logged in, so
//! it errs one way: a name it cannot account for is `Unknown`, never `Clean`.
//!
//! The walk goes by names over the syntax trees of every source file. A name
//! that could mean several project things means all of them. A name that is no
//! project thing must be on one of the short harmless lists below. A type that
//! is used brings its subclasses, constructors, initialisers, properties,
//! operators, overrides and callbacks, and the classes that take it as their
//! first type argument (handlers, validators). Global filters and middleware are
//! not part of one address: the set-up readers judge them.

pub(super) mod build;
mod cancel;
#[cfg(test)]
mod cancel_tests;
mod mapper;
mod names;
mod request;
mod state;
mod syntax;
mod unread;
mod walk;
mod world;

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use conv_core::model::{Project, SourceFile};
use tree_sitter::{Parser, Tree};

use crate::csharp::detect;
use walk::{Level, Walk};
use world::{Member, World};

#[cfg(test)]
pub(super) use syntax::kinds_outside;

/// What the code of an address touches; the text is the way to it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Reach {
    Clean,
    Saves(String),
    /// Nothing writes, and what is read of the request is only who calls.
    User(String),
    /// Nothing writes, but more than who calls is used: headers, cookies,
    /// session, user or sign-in services.
    Request(String),
    Unknown(String),
}

/// Pieces of code of one walk; more is not read.
const MOST_UNITS: usize = 3_000;
/// Levels of syntax in one piece of code; deeper is not read.
const MOST_DEPTH: usize = 400;
/// Syntax nodes of one walk.
const MOST_NODES: usize = 1_500_000;

/// Names that read who calls.
#[rustfmt::skip]
const USER: &[&str] = &[
    "HttpContext", "User", "ClaimsPrincipal", "ClaimsIdentity", "Claim", "Claims", "ClaimTypes",
    "Principal", "CurrentPrincipal", "Identity", "IIdentity", "IPrincipal", "IsAuthenticated",
    "IsInRole", "FindFirst", "FindFirstValue", "IHttpContextAccessor", "HttpRequest", "Request",
    "Headers", "Cookies", "Session", "IAuthenticationService", "IAuthorizationService",
    "AuthenticateAsync", "AuthorizeAsync", "SignInAsync", "SignOutAsync", "UserManager",
    "SignInManager", "Authorize", "FromHeader", "Thread",
];
/// The names of `USER` that only read who calls; the others can also change
/// something.
#[rustfmt::skip]
const VERIFIED: &[&str] = &[
    "HttpContext", "User", "ClaimsPrincipal", "ClaimsIdentity", "Claim", "Claims", "ClaimTypes",
    "Principal", "Identity", "IIdentity", "IPrincipal", "IsAuthenticated", "IsInRole",
    "FindFirst", "FindFirstValue", "IHttpContextAccessor", "Authorize",
];
/// Starts of member names that write.
#[rustfmt::skip]
const SAVING: &[&str] = &[
    "SaveChanges", "Add", "Remove", "Update", "Attach", "Execute", "FromSql", "SqlQuery",
    "BeginTransaction", "CommitTransaction", "UseTransaction", "TryAdd", "TryRemove",
    "TryUpdate", "GetOrAdd", "Write", "Delete",
];
const SAVING_MEMBERS: &[&str] = &["Entry", "ChangeTracker", "Database"];
/// Types that reach files, the network, processes, mail, queues or a cache.
#[rustfmt::skip]
const SAVING_TYPES: &[&str] = &[
    "File", "Directory", "FileInfo", "DirectoryInfo", "FileStream", "StreamWriter", "Process",
    "HttpClient", "IHttpClientFactory", "WebClient", "Socket", "TcpClient", "SmtpClient",
    "IEmailSender", "IMemoryCache", "IDistributedCache", "HybridCache", "ServiceBusClient",
];
/// Words that are never read.
#[rustfmt::skip]
const OPAQUE: &[&str] = &[
    "dynamic", "IServiceProvider", "IServiceScopeFactory", "IServiceScope", "Activator",
    "Assembly", "MethodInfo", "PropertyInfo", "DllImport", "LibraryImport",
];
/// Types of the framework whose values do nothing beyond themselves.
#[rustfmt::skip]
const TYPES: &[&str] = &[
    "string", "int", "long", "short", "byte", "sbyte", "uint", "ulong", "ushort", "bool", "char",
    "double", "float", "decimal", "object", "void", "nint", "nuint", "var", "String", "Int32",
    "Int64", "Boolean", "Double", "Decimal", "Object", "Byte", "Char", "Guid", "DateTime",
    "DateTimeKind", "DbUpdateException", "SqlException", "SqliteException", "NumberStyles",
    "JsonIgnoreCondition", "DateTimeOffset", "DateOnly", "TimeOnly", "TimeSpan", "Math",
    "Convert", "Enum", "Nullable", "Array", "Uri", "Version", "StringComparison",
    "StringComparer", "StringSplitOptions", "StringBuilder", "CultureInfo", "Encoding", "List",
    "IList", "IReadOnlyList", "ICollection", "IReadOnlyCollection", "IEnumerable", "IEnumerator",
    "IAsyncEnumerable", "Dictionary", "IDictionary", "IReadOnlyDictionary", "HashSet", "ISet",
    "KeyValuePair", "Queue", "Stack", "Enumerable", "IQueryable", "IOrderedQueryable",
    "IGrouping", "Func", "Action", "Predicate", "Task", "ValueTask", "CancellationToken",
    "Exception", "ArgumentException", "ArgumentNullException", "InvalidOperationException",
    "NotImplementedException", "NotSupportedException", "KeyNotFoundException",
    "ApplicationException", "HttpStatusCode", "CascadeMode", "PasswordVerificationResult", "StatusCodes", "DbContext", "DbContextOptions",
    "DbSet", "ModelBuilder", "EntityTypeBuilder", "DeleteBehavior", "IDbContextTransaction",
    "IEntityTypeConfiguration", "IMediator", "ISender", "IPublisher", "Unit", "IRequest",
    "IRequestHandler", "IStreamRequest", "IStreamRequestHandler", "INotification",
    "INotificationHandler", "IPipelineBehavior", "IStreamPipelineBehavior",
    "RequestHandlerDelegate", "MessageHandlerDelegate", "ICommand", "IQuery", "ICommandHandler",
    "IQueryHandler", "IRequestPreProcessor", "IRequestPostProcessor", "IBaseRequest", "IMessage",
    "AbstractValidator", "IValidator", "ValidationContext", "ValidationException",
    "ValidationResult", "ValidationFailure", "Controller", "ControllerBase", "ActionResult",
    "IActionResult", "ObjectResult", "OkObjectResult", "OkResult", "NotFoundResult", "Results",
    "IResult", "TypedResults", "ModelStateDictionary", "IActionFilter", "IAsyncActionFilter",
    "ActionFilterAttribute", "ActionExecutingContext", "ActionExecutedContext",
    "ActionExecutionDelegate", "JsonConverter", "Utf8JsonReader", "Utf8JsonWriter",
    "JsonSerializerOptions", "IValidatableObject", "IDisposable", "IAsyncDisposable",
    "IComparable", "IEquatable", "ILogger", "Expression",
];
/// Methods of those types, of LINQ, of EF reading and of validation.
#[rustfmt::skip]
const CALLS: &[&str] = &[
    "Where", "Select", "SelectMany", "OrderBy", "OrderByDescending", "ThenBy",
    "ThenByDescending", "GroupBy", "Join", "Distinct", "Skip", "Take", "First", "FirstOrDefault",
    "Single", "SingleOrDefault", "Last", "LastOrDefault", "Any", "All", "Count", "LongCount",
    "Sum", "Min", "Max", "Average", "Contains", "ContainsKey", "TryGetValue", "ToList",
    "ToArray", "ToDictionary", "ToHashSet", "Concat", "Union", "Intersect", "Except", "Reverse",
    "Zip", "Aggregate", "OfType", "Cast", "AsEnumerable", "AsQueryable", "DefaultIfEmpty",
    "SequenceEqual", "Empty", "Range", "Repeat", "AsNoTracking", "AsSplitQuery", "Include",
    "ThenInclude", "IgnoreQueryFilters", "ToListAsync", "ToHashSetAsync", "ToArrayAsync",
    "ToDictionaryAsync", "FirstAsync", "FirstOrDefaultAsync", "SingleAsync",
    "SingleOrDefaultAsync", "AnyAsync", "AllAsync", "CountAsync", "LongCountAsync", "SumAsync",
    "MinAsync", "MaxAsync", "FindAsync", "Find", "ToString", "Equals", "GetHashCode",
    "CompareTo", "Parse", "TryParse", "Format", "Split", "Trim", "TrimStart", "TrimEnd",
    "ToLower", "ToUpper", "ToLowerInvariant", "ToUpperInvariant", "Replace", "Substring",
    "StartsWith", "EndsWith", "IndexOf", "LastIndexOf", "IsNullOrEmpty", "IsNullOrWhiteSpace",
    "PadLeft", "PadRight", "Append", "AppendLine", "Abs", "Round", "Floor", "Ceiling",
    "GetValueOrDefault", "HasValue", "NewGuid", "WhenAll", "WhenAny", "FromResult",
    "ConfigureAwait", "ThrowIfCancellationRequested", "ThrowIfNull", "Send", "Publish",
    "CreateStream", "RuleFor", "RuleForEach", "NotEmpty", "NotNull", "MaximumLength",
    "MinimumLength", "EmailAddress", "Must", "MustAsync", "When", "Unless", "SetValidator",
    "Validate", "ValidateAsync", "WithMessage", "WithErrorCode", "Matches", "Length",
    "GreaterThan", "GreaterThanOrEqualTo", "LessThan", "LessThanOrEqualTo", "InclusiveBetween",
    "IsInEnum", "ChildRules", "Entity", "HasKey", "HasOne", "HasMany", "WithOne", "WithMany",
    "HasForeignKey", "OnDelete", "Property", "IsRequired", "HasMaxLength", "ToTable", "HasIndex",
    "IsUnique", "HasColumnName", "OwnsOne", "Ignore", "HasQueryFilter", "HasConversion",
    "SpecifyKind", "OnModelCreating", "ApplyConfigurationsFromAssembly", "Ok", "NotFound",
    "BadRequest", "NoContent", "StatusCode", "nameof",
];
/// Properties of those types.
#[rustfmt::skip]
const MEMBERS: &[&str] = &[
    "Length", "Count", "Value", "HasValue", "Key", "Values", "Keys", "Result", "Empty",
    "CompletedTask", "MaxValue", "MinValue", "Year", "Month", "Day", "Date", "Ordinal",
    "OrdinalIgnoreCase", "InvariantCulture", "InvariantCultureIgnoreCase", "UTF8", "Message",
    "Errors", "PropertyName", "Number", "SqliteExtendedErrorCode", "InnerException", "None",
    "WhenWritingNull", "WhenWritingDefault", "ErrorMessage", "IsValid",
];
/// Members of a harmless type that depend on when or where it runs.
const UNSTEADY: &[&str] = &["Now", "UtcNow", "Today", "Shared"];
/// Attributes that change nothing this walk looks for. Filters named by
/// `typeof` are walked like any other type.
#[rustfmt::skip]
const ATTRIBUTES: &[&str] = &[
    "ApiController", "Route", "HttpGet", "HttpPost", "HttpPut", "HttpDelete", "HttpPatch",
    "HttpHead", "HttpOptions", "AllowAnonymous", "NonAction", "Produces", "Consumes",
    "ProducesResponseType", "ProducesDefaultResponseType", "ApiExplorerSettings", "FromBody",
    "FromQuery", "FromRoute", "FromServices", "FromForm", "JsonConverter", "JsonPropertyName",
    "JsonIgnore", "JsonInclude", "Required", "MaxLength", "MinLength", "StringLength", "Range",
    "Key", "Column", "Table", "NotMapped", "Flags", "Obsolete", "ServiceFilter", "TypeFilter",
    "Serializable", "Display", "Description",
];
/// Methods the language or a library calls without their name in the source.
#[rustfmt::skip]
const IMPLICIT: &[&str] = &[
    "ToString", "Equals", "GetHashCode", "CompareTo", "Dispose", "DisposeAsync", "GetEnumerator",
    "GetAsyncEnumerator", "MoveNext", "MoveNextAsync", "Deconstruct", "GetAwaiter", "Parse",
    "TryParse", "BindAsync", "Validate",
];
/// Bases that make a class a request: it must have a handler.
#[rustfmt::skip]
const REQUESTS: &[&str] = &[
    "IRequest", "IStreamRequest", "INotification", "ICommand", "IQuery", "IBaseRequest",
];
/// Bases of classes that run around every request that is sent.
#[rustfmt::skip]
const AROUND: &[&str] = &[
    "IPipelineBehavior", "IStreamPipelineBehavior", "IRequestPreProcessor",
    "IRequestPostProcessor", "IRequestExceptionHandler", "IRequestExceptionAction",
    "MessagePreProcessor", "MessagePostProcessor", "MessageExceptionHandler",
];

/// Parsed sources of the whole project, build output left out.
fn parse(project: &Project) -> (Vec<&SourceFile>, Vec<Tree>) {
    let mut parser = Parser::new();
    let ready = parser
        .set_language(&tree_sitter_c_sharp::LANGUAGE.into())
        .is_ok();
    let mut sources = Vec::new();
    let mut trees = Vec::new();
    // The sources of the converted app and what it references, if known.
    let app: Option<BTreeSet<String>> =
        detect::detect(project).map(|found| found.sources.into_iter().collect());
    for file in &project.files {
        if app.as_ref().is_some_and(|a| !a.contains(&file.path)) {
            continue;
        }
        let built = format!("/{}", file.path);
        if !file.path.ends_with(".cs") || built.contains("/obj/") || built.contains("/bin/") {
            continue;
        }
        if let Some(tree) = ready.then(|| parser.parse(&file.text, None)).flatten() {
            sources.push(file);
            trees.push(tree);
        }
    }
    (sources, trees)
}

/// `line` picks one of the actions of a name: the one whose head (attributes
/// to name) holds it.
fn walked(
    world: &World<'_>,
    file: &str,
    controller: &str,
    action: &str,
    line: Option<usize>,
) -> Reach {
    if let Some(why) = &world.broken {
        return Reach::Unknown(why.clone());
    }
    let mut walk = Walk {
        world,
        units: Vec::new(),
        seen: BTreeSet::new(),
        queue: VecDeque::new(),
        touched: BTreeSet::new(),
        used: BTreeSet::new(),
        behaviours: BTreeMap::new(),
        worst: (Level::Clean, String::new()),
        beyond: None,
        reads_caller: false,
        nodes: 0,
        sends: false,
    };
    let start = (0..world.types.len()).find(|&t| {
        let ty = &world.types[t];
        ty.name == controller && world.sources[ty.file].path == file
    });
    let Some(start) = start else {
        return Reach::Unknown(format!("{controller} is not found"));
    };
    let mut actions: Vec<Member<'_>> = world
        .methods
        .get(action)
        .into_iter()
        .flatten()
        .copied()
        .filter(|m| world.above(start).contains(&m.owner))
        .collect();
    let declared = |m: &Member<'_>| {
        let name = m.node.child_by_field_name("name");
        let head = m.node.start_position().row + 1..=name.map_or(0, |n| n.start_position().row + 1);
        line.is_some_and(|l| head.contains(&l))
            && world.sources[world.types[m.owner].file].path == file
    };
    // With no action at that line, all of the name are walked.
    if actions.iter().any(declared) {
        actions.retain(declared);
    }
    if actions.is_empty() {
        return Reach::Unknown(format!("{controller}.{action} is not found"));
    }
    // The controller and what it is nested in or derived from.
    for t in world.above(start) {
        walk.touch(t, None, false);
    }
    for m in actions {
        walk.push(m.node, m.owner, None, false);
    }
    walk.run();
    let (level, way) = walk.worst;
    // A write is judged by both: that it saves hides neither (row 2983).
    let writes = world.saving.is_some();
    match level {
        Level::Clean => Reach::Clean,
        Level::Saves if writes && walk.beyond.is_some() => Reach::Request(way),
        Level::Saves if writes && walk.reads_caller => Reach::Saves(format!("{way}{AND_READS}")),
        Level::Saves => Reach::Saves(way),
        Level::User if walk.beyond.is_some() => Reach::Request(way),
        Level::User => Reach::User(way),
        Level::Unknown => Reach::Unknown(way),
    }
}

/// A source outside the app that can still change what its names mean.
fn outside(file: &SourceFile) -> Option<String> {
    let text = file.text.trim_start_matches('\u{feff}');
    // The two tokens: comments and literals are not code. A file that does not
    // read is judged by the two words anywhere in it.
    let words = || text.contains("global") && text.contains("using");
    let global = crate::csharp::syntax::parse(text).map_or_else(words, |tree| {
        let root = tree.root_node();
        crate::csharp::syntax::tokens(root, text)
            .windows(2)
            .any(|w| w[0].0 == "global" && w[1].0 == "using")
            || root.has_error() && words()
    });
    global.then(|| {
        format!(
            "{} is not part of the walk and has global usings",
            file.path
        )
    })
}

/// What the actions of this name in `controller` of `file` can touch.
#[cfg(test)]
pub(super) fn reach(project: &Project, file: &str, controller: &str, action: &str) -> Reach {
    reach_at(
        project,
        file,
        controller,
        action,
        None,
        &[],
        (&[], None, &BTreeSet::new()),
    )
}

/// Ends the way of a write that saves and also reads who calls.
pub(super) const AND_READS: &str = "; and it reads who calls";

/// What a walk is told: the converted behaviour, the classes with a save hook
/// (only for a write) and the `[GeneratedRegex]` methods ([`super::known`]).
pub(super) type Reading<'a> = (
    &'a [String],
    Option<&'a [String]>,
    &'a BTreeSet<(String, usize)>,
);

/// The same for the one action declared at `line`.
pub(super) fn reach_at(
    project: &Project,
    file: &str,
    controller: &str,
    action: &str,
    line: Option<usize>,
    written: &[(String, usize)],
    (converted, saving, generated): Reading<'_>,
) -> Reach {
    let (sources, trees) = parse(project);
    // Code that was not read can be what any name means.
    // Folders of built files and tools hold no source; the gate judges a stray.
    let folder = |s: &conv_core::model::Skipped| {
        use conv_core::model::Skipped;
        [
            Skipped::BUILD_OUTPUT,
            Skipped::VERSION_CONTROL,
            Skipped::TOOL_FOLDER,
        ]
        .iter()
        .any(|why| s.path.ends_with('/') && s.reason.starts_with(why))
    };
    let closes = |s: &&conv_core::model::Skipped| !folder(s) && !unread::harmless(project, s);
    if let Some(skipped) = project.skipped.iter().find(closes) {
        let (path, why) = (&skipped.path, &skipped.reason);
        return Reach::Unknown(format!("{path} is not read ({why})"));
    }
    if let Some(file) = project
        .files
        .iter()
        .find(|f| f.path.ends_with(".cs") && !sources.iter().any(|s| s.path == f.path))
        && let Some(why) = outside(file)
    {
        return Reach::Unknown(why);
    }
    let mut world = world_of(project, sources, &trees);
    world.writers = written
        .iter()
        .filter_map(|(path, start)| world.declared_at(path, *start))
        .collect();
    world.converted = converted.to_vec();
    world.saving = saving.map(<[String]>::to_vec);
    // Only the walk of a write takes them (row 2983).
    if saving.is_some() {
        world.generated = generated
            .iter()
            .filter_map(|(path, start)| world.declared(path, *start))
            .collect();
    }
    walked(&world, file, controller, action, line)
}

/// Whether the request of the action ends with its caller ([`cancel`]): all
/// actions of the name, or the one declared at `line`.
pub(super) fn ends(
    project: &Project,
    file: &str,
    controller: &str,
    action: &str,
    line: Option<usize>,
) -> bool {
    let (sources, trees) = parse(project);
    let world = world_of(project, sources, &trees);
    if world.broken.is_some() {
        return false;
    }
    let Some(start) = world
        .types
        .iter()
        .position(|t| t.name == controller && world.sources[t.file].path == file)
    else {
        return false;
    };
    let mut actions = world
        .methods
        .get(action)
        .into_iter()
        .flatten()
        .copied()
        .filter(|m| m.owner == start)
        .filter(|m| {
            let name = m.node.child_by_field_name("name");
            let head =
                m.node.start_position().row + 1..=name.map_or(0, |n| n.start_position().row + 1);
            line.is_none_or(|l| head.contains(&l))
        })
        .peekable();
    actions.peek().is_some() && actions.all(|m| world.ends_with_caller(m))
}

/// The declarations of the sources, with what the build files bring into view.
fn world_of<'t>(project: &Project, sources: Vec<&'t SourceFile>, trees: &'t [Tree]) -> World<'t> {
    let mut world = World::new(sources, trees);
    let brought = build::brought(project, &|name| world.by_name.contains_key(name));
    world.aliases.extend(brought.aliases);
    world.imported.extend(brought.statics);
    world.broken = world.broken.take().or(brought.unread);
    world
}

/// The report of one sample: every route of the graph with its result.
#[cfg(test)]
pub(super) fn print(root: &std::path::Path) {
    use conv_core::graph::{EdgeKind, NodeKind};
    let project = match conv_core::scan::scan(root) {
        Ok(project) => project,
        Err(why) => return println!("{why}"),
    };
    let graph = crate::csharp::analyze::analyze(&project).value;
    let (sources, trees) = parse(&project);
    let world = world_of(&project, sources, &trees);
    println!(
        "== {}",
        root.file_name().unwrap_or_default().to_string_lossy()
    );
    for skipped in &project.skipped {
        println!("not read: {} ({})", skipped.path, skipped.reason);
    }
    let mut count = BTreeMap::new();
    for route in graph.nodes.iter().filter(|n| n.kind == NodeKind::Route) {
        let handler = graph
            .edges
            .iter()
            .filter(|e| e.kind == EdgeKind::Handles)
            .filter(|e| e.from == route.id || e.to == route.id)
            .map(|e| if e.from == route.id { &e.to } else { &e.from })
            .find_map(|id| graph.nodes.iter().find(|n| &n.id == id));
        let found = match handler {
            Some(h) => {
                let id = h.id.split_once('#').map_or("", |(_, n)| n);
                let id = id.split('~').next().unwrap_or(id);
                let mut parts = id.rsplit('.');
                let action = parts.next().unwrap_or("");
                let controller = parts.next().unwrap_or("");
                let line = h.line.map(|l| l as usize);
                walked(
                    &world,
                    h.path.as_deref().unwrap_or(""),
                    controller,
                    action,
                    line,
                )
            }
            None => Reach::Unknown("the graph names no handler".into()),
        };
        let (level, way) = match &found {
            Reach::Clean => ("Clean", ""),
            Reach::Saves(w) => ("Saves", w.as_str()),
            Reach::User(w) => ("User", w.as_str()),
            Reach::Request(w) => ("Request", w.as_str()),
            Reach::Unknown(w) => ("Unknown", w.as_str()),
        };
        *count.entry(level).or_insert(0) += 1;
        println!("{} | {level} | {way}", route.name);
    }
    println!("{count:?}");
}

#[cfg(test)]
mod outside_tests {
    use super::{SourceFile, outside};

    /// Comment marks inside a comment or a directive hide nothing.
    #[test]
    fn a_global_using_is_found_by_its_tokens() {
        let using = "global using static App.U;\n";
        for before in [
            "// the files of src/*\n",
            "#region /*\n#endregion\n",
            "\u{feff}global /* x */",
            "",
        ] {
            let text = format!("{before}{using}");
            let found = outside(&SourceFile::new("t/G.cs", &text));
            assert!(found.is_some(), "{text}");
        }
        for clean in [
            "// global using App;\n",
            "class C { string s = \"global using\"; }\n",
            "using System;\n",
        ] {
            let found = outside(&SourceFile::new("t/G.cs", clean));
            assert!(found.is_none(), "{clean}");
        }
    }
}
