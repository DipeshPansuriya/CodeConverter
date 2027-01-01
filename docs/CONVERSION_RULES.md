# Conversion rules: C# ASP.NET to Rust Axum (POC)

Rule book for PLAN step 6 (Rust writer) and step 7 (C# rules). Owner: Mahesh. Row 2694. Date: 2026-12-22.
If a shape is not here, do not invent one: leave a stub (`BE-X007`) and add the rule here first. A rule change updates this file in the same commit (PLAN 10).

**How it was checked.** Rust shapes were built in a scratch project with rustc 1.100.1 and the exact crates of PLAN 8.2 (`cargo clippy -- -D warnings` clean, key behaviour called over HTTP). C# behaviour: **[doc]** = read on Microsoft Learn (list at the end); **[U]** = UNVERIFIED (.NET was not run).

## 0. Basics

| Topic | Rule |
|---|---|
| Codes | `BE-R` rule applied (green), `BE-W` warning (amber), `BE-X` manual (red, stub), `BE-N` not needed (a stub, counted apart) |
| Warning scope | **item**: goes on the function, makes it amber. **project**: listed once in `Report.diagnostics`, colours nothing |
| Hole or X | **Hole** (LLM): everything the body needs exists in the output. **X** (no LLM call): it needs something that does not (database, DI container, config, `HttpContext`, a NuGet package) |
| Never | Drop a function, leave a route more open than in C#, or change behaviour without a code |
| Compiler warnings | Passed on from `cargo check` (`warning[unused_must_use]: ..`). One on a function makes it Written, please check; lints about unused code or naming do not |
| Return type | **Every method returns `AppResult<T>`** (`T` = `()` for `void`/`Task`), because any C# method can throw. Not for constructors (R006), `const`, helpers the writer adds |
| Names | Source names kept in their C# case. Writer adds `#[allow(non_snake_case)]` or `non_upper_case_globals` where needed |

## 1. Codes

### Rules applied
| Code | Source | Output | Falls back to |
|---|---|---|---|
| R001 | `Folder/Name.cs` | `src/Folder/Name.rs` and module tree | never |
| R002 | `Program.cs` | `src/main.rs` from template, its types in `src/Program_types.rs` | its statements: X003, X004, X005; route mappings: X013; the rest: X014 |
| R003 | namespace, class | module, `pub struct` + `impl` | base class: see 2.7 |
| R004 | nested class | module or same file module (2.3) | never |
| R005 | method | signature; overloads `_2` | type not in 3.1: X008 |
| R006 | constructor | `new`, `new_2` | other statements: hole |
| R007 | property, field | struct field, or method | each `accessor` symbol is its own function: hole |
| R008 | record, DTO | serde struct | custom converter: X012 |
| R009 | enum | `enum` | `[Flags]`: X007 |
| R010 | interface | `trait` | default, generic or static member: X007 |
| R011 | controller and routes | Axum router | X009, X010 |
| R012 | action parameters | extractors | `IFormFile`: X008; `[FromServices]`: X003 |
| R013 | action results | status and body | other helper (`File`, `SignIn`, `Challenge`): X007 |
| R014 | exceptions | `AppError` | `when` filter, rethrow of a changed object: hole |
| R015 | types and literals | table 3.1 | X008 |
| R016 | simple statements | table 3.6 | hole |
| R017 | `const`, `static` | `const`, `LazyLock` | mutated static: W019 |

### Warnings (behaviour differs)
| Code | Scope | What differs from C# |
|---|---|---|
| W001 | item | A name changed (overload, invalid identifier, clash) |
| W002 | project | JSON input is stricter: property names are case-sensitive and `"5"` is not a number. C# web defaults accept both [doc] |
| W003 | project | Error bodies are `{"title","status"}` only. C# adds `type`, `traceId`, per-field `errors` [doc] |
| W004 | not emitted | was: URL matching by written casing only. Routes are now found as ASP.NET finds them (2.13j) |
| W005 | item | A class instance is cloned or passed by value; C# shares one object |
| W006 | item | Exception status is used although the source has no handler that maps it: C# would answer 500 [U] |
| W007 | item | `DateTime`/`DateTimeOffset`: see 2.11 |
| W008 | item | `Dictionary`/`HashSet` order is random; C# usually keeps insertion order [U] |
| W009 | item | Text: culture-aware compare, case, sort or format becomes ordinal; `char` is not UTF-16; very large numbers print differently |
| W010 | item | Float rounding or out-of-range number cast may differ [U] |
| W011 | item | `CancellationToken` dropped, or a sync method became `async` |
| W012 | item | Enum input outside the declared values gives 400; C# accepts it [U] |
| W013 | item | Nullable is off, or a non-nullable field with no initialiser is `""`/empty instead of `null` |
| W014 | item | `private set`/`init` became a public field |
| W015 | item | `Dispose` is kept but nothing calls it automatically |
| W016 | item | `Location` header is relative; C# `CreatedAtAction` sends an absolute URL [U] |
| W017 | item | `x!` became `unwrap`: fails at that line, not at first use |
| W018 | item | not used: what is copied from a base behaves the same (`spikes/b2c`) |
| W019 | item | Mutated static data is behind a `Mutex` |
| W020 | item | Method returns `&mut T` to keep C# shared-object changes |
| W021 | item | Static constructor is kept as `new_N` but nothing runs it: C# runs it before the type is first used [U] |
| W022 | item | Validation messages are the English ones of the library |
| W023 | item | Rows saved together may be read back in another order on PostgreSQL when no order is asked (3.19) |
| W024 | item | A page of rows asked without an order, as the old code did: which rows stand on it is the database's choice |

**Where the rules put them.** No green item may differ, so:
- W007, W008, W009: every function whose signature or body reaches such a type, also through the fields of a class, and every field of that kind (the type is then amber). W009 also for a `decimal` put into text and for a `double`/`float` field or result.
- W006: the exception constructor and every function that throws it with a status other than 500.
- W011: also a trait method and a constructor whose `CancellationToken` is dropped.
- W012: every controller action whose input reaches an enum.
- W014: `{ get; }`, `private set`, `protected set`, `init` and record parameters.
- W015: every method `Dispose()` or `DisposeAsync()`.
- W016, W017: no rule writes `CreatedAtAction`, `Created` or `x!`, so the function is a hole. W018: not used (2.7). W020: not built, the function is a stub. W021: from the name plan; the constructor is a stub.
- W013: see 2.9.

### Manual (stub)
| Code | Cause |
|---|---|
| X001 | Body not converted: LLM off, reply rejected, or fix cap reached |
| X002 | EF Core, raw SQL, `DbContext`, `IQueryable` |
| X003 | DI registration; a route whose controller needs constructor arguments |
| X004 | Middleware and pipeline (`app.Use...`, custom middleware) |
| X005 | Configuration (`IConfiguration`, `IOptions`, `appsettings`) |
| X006 | `abstract`, a class used through a base-class reference, or a base that is not converted (2.7) |
| X007 | Construct or library with no rule: `lock`, `yield`, events, delegates as members, reflection, operators, indexers, finalizers, `unsafe`, any NuGet package |
| X008 | A type with no mapping, `byte[]` in JSON, `TimeSpan` in JSON, `object` used as a concrete type |
| X009 | Route that Axum cannot express (2.13) |
| X010 | Authorisation or an unknown filter: **route stays closed** (2.13) |
| X011 | Validation attributes (`[Required]`, `[Range]`, ...): input is **not** validated |
| X012 | JSON settings in `Program`/`Startup` or custom converters (naming policy, Newtonsoft, `JsonSerializerOptions`) |
| X013 | Minimal API route mapping (2.15): **route stays registered**, answers 501 |
| X014 | Other top-level statement, or a top-level local function (2.15) |
| X015 | Function in an `#elif`/`#else` branch or an `extension` block (2.16) |
| X016 | The code written for it failed the safety check (section 5.1) |
| X017 | Converter fault: a generated item did not compile and was replaced (section 4.3) |

## 2. Where C# and Rust do not line up

### 2.1 Identifiers
| C# name | Output | Code |
|---|---|---|
| valid Rust identifier | unchanged (Unicode too) | none |
| Rust keyword (`type`, `match`, `mod`, `move`, `ref`, `use`, `fn`, `impl`, `loop`, `trait`, `where`, `gen`, ...) | `r#type`. JSON name stays `type` | none |
| `self`, `Self`, `super`, `crate`, `_` (no raw form) | `self_`, `Self_`, ... | W001 |
| `@name` | treat as `name` | none |
| type or module named like a name the written code uses (`String`, `Option`, `Vec`, `Box`, `Send`, a primitive such as `i32`, `AppError`, `StatusCode`, a crate such as `serde`) | gets `_2` | W001 |
| class `Result` | type kept (the writer spells `std::result::Result`); a module of that name gets `_2` | none |
| static field (an item of its module) named like a type, another static or a parameter of the file | gets `_2` | W001 |
| member named like a function the writer adds (`conv_new`, `default_<field>`) | gets `_2` | W001 |
| two names equal after mapping, or files equal ignoring case | second gets `_2` | W001 |

### 2.2 Files, folders, modules (R001)
- Layout follows **folders, not namespaces**. Namespaces only decide `use` lines.
- Each folder has `mod.rs`. If `Users.cs` sits next to `Users/`, there is **no** `mod.rs`: `Users.rs` declares the children.
- A `\`, a line break or another control or bidirectional character in a file or folder name becomes `_` in the output (W001).
- A stem that is not an identifier keeps its file name and gets `#[path]`. Module name: each bad character becomes `_`, a leading digit gets `_` in front.
- `#[path]` in `mod.rs` or `main.rs` is relative to its folder. In a non-`mod.rs` file it is **still relative to the folder that file is in**, so it needs the subfolder.

```rust
#[allow(non_snake_case)]
#[path = "Startup.Auth.rs"]
pub mod Startup_Auth;          // dotted name
#[path = "2fa.rs"]
pub mod _2fa;                  // leading digit
#[allow(non_snake_case)]
#[path = "Überweisung.rs"]
pub mod Überweisung;           // non-ASCII file modules need #[path]
pub mod r#type;                // type.cs -> type.rs
#[path = "self.rs"]
pub mod self_;

// inside src/Users.rs (not mod.rs):
#[allow(non_snake_case)]
#[path = "Users/Helper.Text.rs"]
pub mod Helper_Text;
```
- Reserved: `conv_runtime.rs`, `conv_routes.rs`, and at the root `main.rs`, `lib.rs`. A source file with such a name gets `_2`; `mod.cs` becomes `mod_.rs` (W001).
- A module named like a dependency crate (`axum`, `serde`, `std`, ...), one of the writer's own modules, or a type in the file that declares it gets `_2` (W001), with `#[path]` to keep the file name.
- A folder whose name is not an identifier (`My.Lib`, `2x`) or not ASCII is declared with `#[path]`, as such a file is.
- Partial class: the `struct` goes in the file whose stem is the class name (else first by path); other files hold `impl crate::..::Name { }`. Fields of those other parts are not in the struct yet: X007 on each and on the home type.
- Visibility: all modules and types are `pub`. Members: `private` gets no modifier, or `pub(crate)` if another module needs it (partial, nested); everything else is `pub`.
- Imports: one `use crate::Folder::File::Type;` per project type named anywhere in the file (bodies too, so hole replies can use short names). No globs, no re-exports. Two types with one short name: full path at each use, no `use`.

### 2.3 Nested classes (R004)
A struct and a module cannot share a name in one Rust module. So:

| Case | Output |
|---|---|
| Outer class is the file's class (`Create` in `Create.cs`) | nested types sit directly in the file module; `Create::Command` is the path. Outer struct is written only if it has its own members |
| Other outer class with only nested types | `pub mod Tools { pub struct Inner; }` |
| Other outer class with members and nested types | `pub struct Box2` plus `pub mod Box2_nested { }` (W001) |

### 2.4 Methods, overloads, `self` (R005)
- First overload in source order keeps the name, then `_2`, `_3` (W001). This matches the `~N` of `SymbolId`. Call sites are rewritten only when the overload is certain; else hole.
- `static` method: no `self`. Static class: unit struct with associated functions. Extension call `x.Foo()` becomes `Class::Foo(x)`.
- Instance method: `&self`, or `&mut self` if it (a) assigns a field or property, also through a local taken from a field, (b) calls `Add`, `Remove`, `Clear`, `Insert` on a field, (c) passes a field as `&mut`, or (d) calls a `&mut self` method. Repeat until nothing changes.
- Optional parameters do not exist: call sites pass the default. Named arguments are put in order.

```rust
pub fn Add(&mut self, name: String) -> AppResult<()> { .. }
pub fn Add_2(&mut self, name: String, times: i32) -> AppResult<()> { .. }   // overload
```

**Defaults.** The index keeps each parameter's default as written (`Param.default`). The router writes a literal default, and the type's own default, itself. Any other default (enum member, constant) is a `conv_default_{Method}_{param}` helper in the controller file; one that cannot be translated closes the route (X007).

**Parameters and references (W005).** C# shares class objects and lists; Rust does not.

| C# use | Signature |
|---|---|
| parameter only read, or stored | owned `T`; caller clones if it uses the value again |
| parameter changed by the callee, `ref`, `out` | `&mut T` |
| both changed and stored | X007 |
| result is an element of a field **and** a caller changes it | `-> AppResult<&mut T>`, method is `&mut self` (W020) |
| result is a stored object nobody changes | owned clone (W005) |

```rust
pub fn Find(&mut self, id: i32) -> AppResult<&mut Order> { .. }
let order = self.Find(id)?;          // order.Status = ... then changes the stored object
```
The writer never adds a `clone` that would hide a later change. If the borrow checker refuses, the function becomes a stub.

### 2.5 Constructors (R006)
- `pub fn new(..) -> Self`; `-> AppResult<Self>` if the body has anything but field assignments. Overloads `new`, `new_2`. `: this(..)` becomes `let mut value = Self::new_2(..);`.
- Fields not assigned get their initialiser, else the default (3.3).
- A static constructor is never `new`: it is `new_N` (`new_2` if the class declares no other) and is **not** run automatically (W021).
- `new X(a) { P = 1 }` becomes `let mut x = X::new(a); x.P = 1;`. With no constructor, a struct literal listing every field.
- A parameter left out of `new` for a positional record or an exception constructor takes its default where it is read exactly: `true`/`false`, a whole number, a plain `"text"`, a `const` (bool, int, long, text) of the same type, `null` or `default` for a nullable, `default` for bool and int. Anything else, or a `Caller..` attribute, is a stub. A named argument is taken only in parameter order. A record initializer may set, in order, parameters after the last one given by an argument. A constructor that needs no default goes before one that does; two left is a stub.

### 2.6 Properties and fields (R007)
| C# | Output |
|---|---|
| field, `{ get; set; }` | `pub` field |
| `{ get; private set; }`, `{ get; init; }` | `pub` field (W014) |
| `=> expr`, get with logic | `fn Name(&self) -> AppResult<T>` |
| set with logic | `fn set_Name(&mut self, value: T) -> AppResult<()>` (W001) |

`{ get; }`, `private set`, `protected set` and `init` become a `pub` field with W014.

A get or set with code is its own symbol (kind `accessor`, id `path#Type.Name.get~1` or `path#Type.Name.set~1`, `init` is `set`, parent = the type, span = the accessor, or `=> expr` for an expression-bodied property). Each has its own part, stub, hole and status. The `property` symbol makes no function. Auto-properties have no accessor symbol.

Names: the getter has the property's name in the name map (both entries share it), the setter is `set_` + that name (W001). If the name is taken (a second accessor from an `#else` branch, or a source method `set_Name`, which wins), the next overload name `_2` is used.

A computed property on a serialised type **is** part of the JSON [U], so the writer emits `Serialize` by hand instead of deriving it. A stubbed getter then fails loudly and is never silently left out.

```rust
impl serde::Serialize for Person {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::{Error, SerializeStruct};
        let mut s = serializer.serialize_struct("Person", 3)?;
        s.serialize_field("first", &self.First)?;
        s.serialize_field("last", &self.Last)?;
        s.serialize_field("full", &self.Full().map_err(|e| Error::custom(e.kind))?)?;
        s.end()
    }
}
```

A field whose type has no mapping is left out of the struct (X008, with a comment in its place), and that struct derives no serde: JSON with a member missing would be a silent change. Functions that use the field are stubs.

### 2.7 Inheritance and interfaces (R010)
- A controller with a base class of the project gets no route (X007, said in the report), also when the base has the `[Route]`. A cycle or more than 16 levels of bases is X006.
- Base class of the project (`inherit.rs`): the derived struct takes over its fields and properties (own first, then the nearest base, as .NET writes JSON). Its methods are written once, on the base; the derived struct gets a method of the same signature that calls it on a value made of the copied fields and keeps what it changed. Constructors: `: base(..)` with positional arguments calls the base's `new` first, then the own assignments; start values of a base with no constructor are read from its declaration (literals, `Guid.NewGuid()`, empty collections). A `virtual` nothing overrides is a plain method; an `override` leaves the base's member out. An abstract base that only shares code is converted.
- `BE-X006`, with the reason in the report: an abstract base that declarations use as a type (needs a call by the object's type); an abstract member; a hidden or overloaded member of a base; an override beside other code of the base; `Equals`/`GetHashCode`/operators in a base; generic, partial or record classes; an attribute on a base; a project interface with members on a base. `base.X()` is not translated. A method of a derived class that calls a base method that changes fields stays a hole.
- Interface: `pub trait Name: Send + Sync`. Interface methods live in `impl Name for Class`, not in the inherent `impl`.
- Every trait method takes `&self`. An implementation that changes `self` (2.4) does not fit and is a stub (X007).

### 2.8 Async (R005)
- `async Task<T>` and `Task<T>`: `async fn` returning `AppResult<T>`. Keep the `Async` suffix. `await x` becomes `x.await`; `ConfigureAwait` is dropped.
- A sync method using `.Result` or `.Wait()` becomes `async`, and so do its callers (W011).
- `CancellationToken` parameter is dropped (W011). `Task.WhenAll` and `Task.WhenAny`: no rule, a stub (X007) and never a hole: awaiting one after the other would change timing and which error is returned, and the reply filter refuses `tokio::join!` (section 5). A task that is started and never awaited: X007 (a dropped Rust future never runs).
- In traits and trait impls, `async fn` cannot be used through `dyn`. Always this form:

```rust
fn FindAsync<'a>(
    &'a self,
    id: i32,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = AppResult<Option<String>>> + Send + 'a>> {
    Box::pin(async move { /* body: this is what a hole fills */ })
}
```

### 2.9 Null (R015)
- `T?` is `Option<T>`, everything else is `T`. `Option` for every reference type when nullable is off is not built.
- Nullable counts as on in a file that says `#nullable enable`, or whose project says `<Nullable>enable</Nullable>` (project settings below); never in a file with `#nullable disable`. Elsewhere W013 goes on every function with a non-`?` reference parameter or that reads such a field, and on every such field.
- A constructor that leaves such a field without an initialiser, or with `null!`, gets W013.
- `x == null` is `x.is_none()`; `?.` is `as_ref().and_then/map`; `??` is `unwrap_or_else`; `x!` is `unwrap()` (W017).
- Non-nullable `string` without initialiser (`= null!`) starts as `String::new()` (W013).

**Project settings.** `Converter::settings` gives each source file the facts of its project (`FileIndex::settings`), read from the nearest `Directory.Build.props` above the `.csproj` and then the `.csproj`: `Nullable` and `CheckForOverflowUnderflow`. Nothing is evaluated. A value behind a `Condition`, a `Choose`, a `$(..)` or a file with `<Import>` that does not set it is `unknown`; the report says what was not read (also a props file above the source folder, and `Directory.Build.targets`, which are never read). `Nullable` `unknown` counts as off.

### 2.10 Exceptions (R014)
```rust
pub struct AppError { pub status: StatusCode, pub kind: &'static str, pub message: String }
pub type AppResult<T> = Result<T, AppError>;
```
| C# | Output |
|---|---|
| `class NotFoundException : ApiException` | unit struct of the same name; each constructor is `new`, `new_2` returning `AppError` |
| `throw new NotFoundException(..)` | `return Err(NotFoundException::new(..));` |
| `throw new ArgumentException(..)` and other .NET types | `AppError::new(StatusCode::INTERNAL_SERVER_ERROR, "ArgumentException", msg)` |
| status | literal `HttpStatusCode.X` or number passed to the base constructor; else 500. No handler in the source: W006 |
| `catch (X e)` | `Err(e) if e.kind == "X"`, listing every project class derived from `X` |
| `catch (Exception)` | any `Err`. Panics (index out of range) are **not** caught (W010) |
| `e.Message` / own status property | `e.message` / `e.status`; other members: X007 |
| `try`/`finally` | run the `try` body in an `async` block, then the finally code, then return the result. `return` or `break` inside `try` makes it a hole |

**Constructors (row 2879).** An `AppError` holds a status, a kind and a message. A constructor that keeps more than that is a stub (X007).

| C# constructor | Output |
|---|---|
| body empty, `: base(HttpStatusCode.X, msg)` or a number | that status |
| body `StatusCode = p;` (an own property with `Status` in its name, or of type `HttpStatusCode`), `p` an `int` | `p` as the status; a number outside 100 to 999 is 500 |
| the same with `p` an `HttpStatusCode` | `p`, typed `axum::http::StatusCode` |
| `: this(..)` of the one other constructor with as many parameters, empty body | `Self::new(..)`; `(int)code` is `i32::from(code.as_u16())` |
| any other assignment, two sources of the status, `this(..)` in a class with a primary constructor | stub |

`throw new X(..)` with two constructors of one length picks by the `HttpStatusCode.` argument, and stays unconverted if that does not settle it. A status passed by a caller is W006.

**Derived and library exceptions.** A constructor is also a stub (X007) when the class has a `Status` field or property that the constructor does not set, or passes no literal status and its base is a project exception or a library exception that is not one of the plain .NET ones (`Exception`, `ApplicationException`, `SystemException`, `Argument*`, `InvalidOperationException`, `NotSupportedException`, `NotImplementedException`, `KeyNotFoundException`, `FormatException`): the base may answer another status.

A constructor that takes an `int` or `HttpStatusCode` parameter, passes no literal status to the base and sets no status property is a stub (X007): the status is the caller's, never assumed to be 500.

```rust
pub struct NotFoundException;
impl NotFoundException {
    pub fn new(entity: String, id: uuid::Uuid) -> AppError {
        AppError::new(StatusCode::NOT_FOUND, "NotFoundException", format!("{entity} {id} was not found"))
    }
}

let result: AppResult<i32> = async {
    s.trim().parse::<i32>().map_err(|_| AppError::internal("FormatException"))
}
.await;
let result = match result {
    Err(e) if e.kind == "FormatException" => Ok(0),
    other => other,
};
self._hits += 1;          // finally
result
```
The message of a 5xx error is logged, never sent.

**The value an error handler sends** (`errors` of a `RestException`): where the class line is `(HttpStatusCode code, object? value)`, each the start value of one property, another constructor `: this(status, x)` is `AppError::new(..).with_value(..)`; `x` is a text or a `new Dictionary<string, string | string[]> { [k] = v }` of texts. The value is kept, **not sent** (W003): the handler that says how is not converted. Any other shape is a stub.

### 2.11 DateTime
| C# | Output | Notes |
|---|---|---|
| `DateTime` | `chrono::DateTime<Utc>` | W007. Input without offset is read as UTC; output always ends in `Z`. C# output depends on `Kind` [U] |
| `DateTime.UtcNow` | `chrono::Utc::now()` | |
| `DateTime.Now` | `chrono::Local::now().with_timezone(&Utc)` | W007: offset is lost |
| `DateTimeOffset` | `DateTime<FixedOffset>` | W007: input without offset gives 400 |
| `DateOnly`, `TimeOnly` | `NaiveDate`, `NaiveTime` | |
| `TimeSpan` | `chrono::TimeDelta` in code; X008 in JSON | |
| default value | `conv_runtime::datetime_min` / `date_min` (year 1) | chrono's own default is 1970, never use it. `DateTimeOffset` not nullable: same, with offset 0 |

A `DateTime` field gets `deserialize_with = "crate::conv_runtime::utc"`, a `DateTime?` field gets `default, deserialize_with = "crate::conv_runtime::utc_opt"`. Fractions print with up to 9 digits (C#: 7 [U]).

### 2.12 JSON (R008)
| Point | Rule |
|---|---|
| Field names | **Always** an explicit `#[serde(rename = "..")]`, computed like .NET camelCase (`URL` to `url`, `IOStream` to `ioStream`, `UserName` to `userName`) [doc: camelCase default; [U]: the acronym cases]. Never `rename_all` |
| `[JsonPropertyName("x")]` | `rename = "x"` [doc] |
| `[JsonIgnore]` | `skip` |
| field, or property that is not `public` | `skip`: not in .NET JSON [doc]. `[JsonInclude]` keeps it |
| initialiser | `default = "Type::default_Name"`, also for `T?` and `DateTime`; `= ""` is `default`. A record parameter default counts as one (literals only). Of a `T?` only `null` and `default` are `None`: `int? x = 0` is `Some(0)` |
| initialiser that cannot be translated | X007, and the member is **required** in the input: never a made-up value. On a member nothing sends (next rows) the start function is `unimplemented!` |
| `required`, `[JsonRequired]` | no default; `T?` takes `deserialize_with = "serde::Deserialize::deserialize"`, so a missing member is an error |
| no public `set` or `init` (and no `[JsonInclude]`) | `skip_deserializing`: .NET never sets it from input |
| class with a declared constructor (not a record) | no serde derive: .NET would run the constructor |
| `[JsonIgnore(Condition = ..)]` | `Always`: `skip`. `Never`: written and read. `WhenWritingNull`: `skip_serializing_if = "Option::is_none"`. Another condition: X012, no serde derive |
| `[JsonNumberHandling]`, `[JsonExtensionData]` | X012 |
| `null` values | written as `null`; `WhenWritingNull` adds `skip_serializing_if = "Option::is_none"` |
| Missing property in input | non-nullable reference type: no default, so 400 [doc]. Value type, list with initialiser: `default`. `T?`: `None` |
| Unknown property | ignored |
| `decimal` | JSON number with scale kept (`1.50`), from the two `rust_decimal` features in section 6 |
| Dictionary keys | unchanged [doc] |
| Enum | number [doc]; with `JsonStringEnumConverter`, plain derive (names), a naming policy adds `rename` |
| Which types derive serde | every class, record, struct whose fields are all data. Service holders do not |
| Never emit | `flatten`, `untagged`, `tag` (they break with exact decimals) |

```rust
#[allow(non_snake_case)]
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct UserDto {
    #[serde(rename = "id", default)]
    pub Id: i32,
    #[serde(rename = "name")]                       // string: required
    pub Name: String,
    #[serde(rename = "nickName")]                   // string?
    pub NickName: Option<String>,
    #[serde(rename = "url", default = "UserDto::default_URL")]   // = "/"
    pub URL: String,
    #[serde(rename = "createdAt", default = "crate::conv_runtime::datetime_min", deserialize_with = "crate::conv_runtime::utc")]
    pub CreatedAt: chrono::DateTime<chrono::Utc>,
    #[serde(skip)]                                  // [JsonIgnore]
    pub Secret: Option<String>,
}
```
`record Money(decimal Amount, string Currency)` has the same shape and also derives `PartialEq` (records compare by value). Classes do not: `==` on two objects is a hole.

Enum (R009): explicit values kept, `#[default]` on the member with value 0 (no such member: X008).
```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize)]
#[serde(into = "i32", try_from = "i32")]
pub enum Status { #[default] Active = 0, Banned = 5 }
impl From<Status> for i32 { fn from(value: Status) -> i32 { value as i32 } }
impl TryFrom<i32> for Status {
    type Error = &'static str;
    fn try_from(value: i32) -> Result<Self, Self::Error> {
        match value { 0 => Ok(Self::Active), 5 => Ok(Self::Banned), _ => Err("unknown Status value") }
    }
}
```
An enum bound from route or query also gets `impl FromStr`: member name ignoring case, or number [U].

### 2.13 Controllers and routes (R011, R012)
A controller is a class with `[ApiController]`, or derived from `ControllerBase`, or named `*Controller`. Its methods are converted like any other (`IActionResult` and `ActionResult<T>` become `AppResult<Response>`). Each action also gets a handler `route_{Class}_{Method}` in `src/conv_routes.rs`, which binds input and calls `Class::new().Method(..)` (one controller per request, as in C# [doc]).

```rust
async fn route_UsersController_Get(
    Path(path): Path<HashMap<String, String>>,
    Query(q): Query<Vec<(String, String)>>,
) -> AppResult<Response> {
    let id: i32 = match path.get("p2") {                 // {id:int}: bad value = 404
        Some(v) => conv_runtime::parse(v, StatusCode::NOT_FOUND)?,
        None => 0,
    };
    let page: i32 = match conv_runtime::query(&q, "page") {   // key ignores case; bad value = 400
        Some(v) => conv_runtime::parse(v, StatusCode::BAD_REQUEST)?,
        None => 1,                                        // C# default value
    };
    UsersController::new().Get(id, conv_runtime::query(&q, "q").map(str::to_string), page)
}

Router::new()
    .route("/api/Users/{p2}", get(route_UsersController_Get).delete(route_UsersController_Delete))
    .route("/api/users/{p2}", get(route_UsersController_Get).delete(route_UsersController_Delete))
    .layer(axum::middleware::from_fn(conv_runtime::catch_panic))
```

**Attribute arguments** of `Http*` and `Route`: one plain string literal is the template; `Name = ..` is ignored; `Order = ..` and anything else that cannot be read is X009. An action with several `[Route]` has each of them, for every verb without a template. A verb with a template beside a `[Route]` is closed (X009): ASP.NET gives them different methods.

**Template rules**
| C# | Output |
|---|---|
| `[Route("api/[controller]")]` + `[HttpGet("{id}")]` | joined; `[controller]` = class name without `Controller`, `[action]` = method name |
| action template starting `/` or `~/` | replaces the class prefix |
| any literal with a capital | register as written **and** all lowercase; `front` rewrites a request to it (2.13j) |
| `{id}` | `{pN}`, `N` = segment position from 0, so two routes can never clash on names |
| `{id:int}`, `{id:guid}`, `long`, `bool` | plain `{pN}`; parse failure is 404 |
| other constraints (`min`, `regex`, `alpha`, ...) | X009 |
| `{id?}`, `{page=1}` | register with and without the segment |
| `{**rest}` | `{*pN}`, and the parent path too |
| a catch-all where another route has a parameter (`{*pN}` beside `{pN}`) | the catch-all route is left out (its URLs give 404), X009. Axum would panic at start |
| parameter mixed with text (`{name}.json`) | X009 (Axum panics) |
| two actions with the same method and shape (e.g. `{id:int}` and `{slug}`) | register **one** handler returning 501 with X009. A duplicate makes Axum panic at start |
| several verbs on one path | one `.route` call, `get(..).post(..)` |
| public action with no verb attribute | `any(..)`. `[NonAction]`: no route |
| order | irrelevant: literals beat parameters in both [doc]. Sort by path. `Order =` is X009 |

**Binding** (with `[ApiController]` [doc]; without it, same output plus W002): name in the template = route; complex type = body (`AppJson<T>`, last argument); other = query. `[FromHeader]` = `HeaderMap`. Missing query value: `T?` is `None`; value type takes its default [U]; non-nullable `string` is 400 [doc]. A list takes every repeated key. An empty or blank query or header value is null, as ASP.NET reads it: `None` for a `T?`, 400 for a `string` (also one with a default, and as a list item). A path that only a GET action serves answers `HEAD` with 405 (Axum would run the action). A bad `guid`/number without a constraint is 400. `AppJson` answers 400 for bad JSON, 415 for a wrong content type (C#: 415 [doc]).

**Input C# would check or bind itself closes the action.** A parameter attribute other than `FromBody`, `FromQuery`, `FromRoute`, `FromHeader`, `FromServices`, `FromForm` (X011 for a validation attribute, else X007: a custom binding attribute takes the value from elsewhere). A body or enum type, at any depth, with an attribute on the type (X011; an enum: X007, `JsonConverter` passes), on a member other than `Json*` (X011), or with a base that is not a project type, `IDisposable`, `IEquatable` or `IComparable` (`IValidatableObject` and the like, X011).

**Fail closed (X010).** The handler returns 501 and never calls the method when the action, its controller, a base controller or `Program` has: `[Authorize]`, a fallback or default authorisation policy, a global filter, `RequireAuthorization`, or any attribute not in this list: `ApiController`, `Route`, `Http*`, `AllowAnonymous`, `NonAction`, `Produces*`, `ApiExplorerSettings`, `Consumes`, `From*`, `JsonConverter`. `[AllowAnonymous]` opens a route closed only by a global policy. Custom middleware that may check access (`UseMiddleware`, `app.Use(..)`) closes all routes.

**Routes are closed unless every shape is known** (`rules/guard.rs`). It is an allow list of whole statements, not a list of words to block. A controller route is served only when each statement of `Program.cs` (top level, or `class Program` with nothing but `static Main`) is one of:

| Shape | Allowed |
|---|---|
| builder | `var b = WebApplication.CreateBuilder(args);` (or `CreateSlimBuilder`, with `args` or nothing) |
| app, group | `var app = b.Build();`, `var g = app.MapGroup("/x");` |
| services, no argument | `b.Services.` `AddControllers`, `AddEndpointsApiExplorer`, `AddHttpContextAccessor`, `AddLogging`, `AddOpenApi`, `AddSwaggerGen` |
| registration, no argument | `b.Services.AddSingleton/AddScoped/AddTransient<..>()`, every type argument a class, record or interface of the project that the name can mean there (its namespace surrounds the place, is imported by `using` or `global using`, or is written out) and whose bases (of every part) are again such types, or `IDisposable`/`IAsyncDisposable`. No `typeof`, instance, factory, generic type or framework type |
| logging, no argument | `b.Logging.` `ClearProviders`, `AddConsole`, `AddDebug` |
| pipeline, no argument | `app.` `MapControllers`, `MapOpenApi`, `Run`, `RunAsync` (also with one address literal, also awaited), `UseAuthorization`, `UseDeveloperExceptionPage`, `UseHttpsRedirection`, `UseRouting`, `UseSwagger`, `UseSwaggerUI` |
| endpoints | `app.MapGet/MapPost/MapPut/MapDelete/MapPatch("..", handler)`, also on a group, with `.WithName("..")`, `.WithTags("..")` |
| arguments | judged by syntax node: a route, prefix, address or name is one string literal; a handler is a lambda or a method group (not a member of the app, builder or group) |
| condition | `if (app.Environment.IsDevelopment())` (or `b.`) with allowed calls inside |
| other | a local function declaration, a type declaration, `using` |

Every route is also closed when: `app.MapControllers()` is missing or is inside an `if`; `Program.cs` has a syntax error; the project declares a type named `ControllerBase`, `Controller`, `WebApplication`, `WebApplicationBuilder` or as a trusted attribute (with or without `Attribute`, whatever its base), a static method with a parameter, or an `extension` member, named like an allowed call, or a static field or constructor on `Program`. Without a `Program.cs` no controller route is registered.

**The whole project has to be read and understood** (`csharp/gate.rs`). The rule: what the C# build reads is listed, and anything on that list that was not read completely and understood closes all routes. `REPORT.md` names the first thing that closed them (`every route is closed: ..`). Extensions and the names of build files count in any letter case.

| What the build reads | Must hold |
|---|---|
| scan | no `.cs`, `.csproj`, `.props`, `.targets`, `.rsp`, `.user` file, no `nuget.config` and no link of any name left unread, and no unread folder with `.cs` files (version control and dot folders aside). A `bin` or `obj` folder with `.cs` files must not lie below a project that is built: a project leaves out only its own two |
| projects | exactly one web project (`Microsoft.NET.Sdk.Web`, or a program that uses ASP.NET), one file that starts the program and it is the `Program.cs` that is judged; every other project is referenced by it (tool and test projects aside); every source file belongs to one of them; every `.cs` file a built project compiles is one that is converted |
| project, props, targets files | plain XML, no attribute twice; SDK `Microsoft.NET.Sdk` or `.Web`; only `PropertyGroup` with listed properties and `ItemGroup` with: listed packages, `ProjectReference` to a project that was read, `FrameworkReference Microsoft.AspNetCore.App`, `Using` with `Include`/`Remove` only, a build-describing `AssemblyAttribute`, `InternalsVisibleTo`, `None`, `Content`, `EmbeddedResource`, `Folder`, `Watch`, `SupportedPlatform`. No import, target, condition-chosen element, SDK element, `Compile`, analyzer or reference, no response file. Except on the inert items (`None` to `SupportedPlatform`), no `Include`, `Update` or `Remove` with `;`, `%`, `&`, `*`, `?`, `$(` or `@(` |
| packages | the exact id, or a prefix that ends with `.` (`Microsoft.`, `System.`, `Serilog.` ..), of the list in `gate.rs` |
| package versions | a `PackageVersion` with only `Include` and `Version` (and `Condition`, `Label`) adds no package, so any id is taken. A package the app really takes is named by a `PackageReference`, `GlobalPackageReference` or restore import, and each of those closes on an unknown id. `CentralPackageTransitivePinningEnabled` is not a known property and closes |
| `nuget.config` | only `packageSources` with `clear` and `https://api.nuget.org/v3/index.json`, and `packageSourceMapping` with `clear` or the key `nuget.org` alone (`<package pattern=..>` children). Any other key, attribute, element or section closes, also a changed address for that key |
| `nuget.config` | only `packageSources` with `clear` and `https://api.nuget.org/v3/index.json` |
| `obj/<project>.*.props`, `.targets` | judged as props files. `.nuget.g.props`/`.targets` may also hold what a restore writes: imports of listed packages from the user's package folder |
| `.cshtml`, `.razor` | the Web SDK compiles them and they are not read: they close |
| every `.cs` file | only the directives `#region`, `#endregion`, `#nullable ..` and `#pragma warning disable/restore ..`, none with `/*` (so no `#if`); parses without error; a second, simple reading of the text (`csharp/lexical.rs`) finds the same comments and literals as the parser; no `using X = ..` (but see 2.13e) or `extern alias`; no name with a `\u` escape or unseen character; no unusual line end; no `[ModuleInitializer]`; every `assembly:`/`module:` attribute only describes the build |

**A test project the gate does not read** (`gate.rs`). Its source files are skipped only when all
of this holds: its own project file names `Microsoft.NET.Test.Sdk` (or `Sdk="MSTest.Sdk"`), or sets
`IsTestProject`, with no condition; that file holds only known properties, packages, plain project
references and inert items (no target, no import, no source from elsewhere); no project that is not
a test refers to it; no project of another kind lies beside, above or below its folder; no build
file outside it names it or its folder; and no build file anywhere holds `Compile`, `Import` or a
linked file, or is a shared project. Anything unsure keeps it in. The report lists each file as
"not read for safety: test project".

**Counts.** `analyze` and `convert` take the routes of controllers from one list (`csharp/actions.rs`): the same verb and address twice is two routes. One the new app does not have is listed "found, not converted".

**Browser applications.** The files of a Blazor WebAssembly project are left out (`detect.rs`), except those whose types the server code names.

**Checks in the graph.** A step before every route (middleware, global filter, fallback policy) is not a check on a route: the route is "not known". A mediator behaviour is a check only where the type sent carries `[Authorize]`.

**Open means real code.** An open route whose handler can reach, by the calls of the written Rust, something not converted is not called open: `REPORT.md`, the command line and the window list it apart ("Answer 501 on a part not converted"), with what it stops on and whether a token check stands before it, because code before that part still runs. A stub made inside a query of the data layer is not seen by this reading (L7). The same reading marks each function (API.md, `Reach`): a status is of a function's own body, so a rule-written function that calls a stub stays `converted`, and is counted apart as not working. A route whose action or controller is itself a stub is listed "answers 501 until converted", as before.

**No open route is silent.** No check of this kind can be proven complete, so `REPORT.md`, `report.json` and the command line list first every route that answers without a login check, with its source file, line and why it was judged open, and the number of closed routes with the main reason.

**The new server listens on 127.0.0.1 only**, unless the environment variable `ADDR` names another address. The port is the original's where known (a URL given to `Run`, else `launchSettings.json`, else `Urls` of `appsettings.json`), else 5000.

Not read, so not covered: build files of the machine or the user (MSBuild and NuGet settings outside the folders above, environment variables), what a listed package does when it is built or run, `appsettings`, host and proxy settings (an authentication at the proxy or in IIS `web.config` does not show), and any place where the parser and the compiler read code differently without a trace in comments or literals.

Attributes and their arguments are read from the syntax tree, never from their text.

One controller is closed (X010) when it or a base has: an attribute outside the list above, an `override` member, an attribute outside the list on a field or property, or a declaration inside `#if`. An action inside `#if` is closed: which symbols the real build defines is not known (every `#if` now closes all routes anyway).

```rust
async fn route_UsersController_Delete() -> AppResult<Response> {
    Err(AppError::not_converted("BE-X010"))
}
```
The same shape with `BE-X003` is used when the controller takes something that is not a registered service (2.15b).

#### What stands around a route (`around`)

One ordered list for each route; a route opens only when every entry is `converted`. It only closes more: `Program.cs` is still judged by the shapes above.

| Entry | State |
|---|---|
| middleware of `Program.cs`, in the order added: `UseRouting`, `UseAuthorization`, `UseHttpsRedirection`, `UseDeveloperExceptionPage`, `UseSwagger`, `UseSwaggerUI` with no argument | converted (nothing to write) |
| `UseAuthentication`, `UseCors`, `UseExceptionHandler`, `UseMiddleware<T>` | not converted |
| any other `Use...` on the app | not understood |
| `Filters...`, `Conventions...` in a file that names MVC options, wherever it stands (extension method, condition) | not converted |
| pipeline behaviours, in registration order; only on routes that take `IMediator`/`ISender` | not converted; a behaviour class with no registration that was read: not understood |
| `SaveChanges` override, `SaveChangesInterceptor`, `INotificationHandler<>` (every route) | not converted |
| attribute on the controller or action that may restrict | not converted |
| attribute on a request type or a type inside it, other than JSON naming and binding (`[Required]`, any unknown one) | not understood |
| validator of a request type, where MVC auto validation is on | not converted |
| the settings missing or unreadable | not understood |

EF Core's `[NotMapped]` on a request type closes nothing: neither the binder
nor the JSON reader looks at it. If the project declares or aliases that name,
it closes.

#### 2.13e2 Which method is called (row 2911)

A set-up or middleware method counts only when C# would call it: its name is no step or
registration of the framework, it is a public or internal static method of a static class that is
not nested or `file`, the call is on the app (`builder.Build()`) or on `builder.Services`, and its
namespace is global, around the call, imported by `using` / `global using` of the same project, or
one that `ImplicitUsings` imports. Else the routes close. `<Using Include>` in a project file is not
read (closes).

#### 2.13i Settings keys and `AllowedHosts` (row 2911)

One reader (`csharp/appsettings.rs`) for every settings key the converter looks at. As .NET:
`appsettings.json` and `appsettings.{Environment}.json`, comments skipped, one trailing comma,
sections joined by `:`, no difference of case, a key twice is an error. What it is not sure of
(not JSON as .NET reads it, not UTF-8, a file not read at all) closes.

- Route prefix read from a setting: any settings file that sets the key (or cannot be read), or any
  other non-C# file holding the quoted key, keeps the convention unread.
- `AllowedHosts`: absent, empty, `*`, `[::]` or `0.0.0.0`: any host. A list: checked in the written
  app as `HostFilteringMiddleware` does (`*.name` sub-domains, port dropped, missing Host only for
  HTTP/1.0, empty Host allowed, 400 with the same page), together with what Kestrel refuses before
  (two Host headers, another host than the address written in full, a port that is no number).
  Closes the routes: a name not ASCII, with spaces or other signs, an address with two `:` and no
  brackets, or values that differ between the settings files.
- Not read: environment variables, command line, user secrets, code that sets options (closed anyway).

Source: [HostFilteringMiddleware](https://github.com/dotnet/aspnetcore/blob/main/src/Middleware/HostFiltering/src/HostFilteringMiddleware.cs),
[JsonConfigurationFileParser](https://github.com/dotnet/runtime/blob/main/src/libraries/Microsoft.Extensions.Configuration.Json/src/JsonConfigurationFileParser.cs).

#### 2.13j Finding the route, and route values (row 2911)

`conv_runtime::front` stands before the router and rewrites the path to the registered route:

- fixed parts without regard to ASCII case (compared decoded), one `/` at the end taken (kept in a
  catch-all value); `//` stays 404. A fixed part wins over a value, a value over a catch-all.
- a route value is decoded once, except `%2F`, bytes that are no UTF-8 and broken codes, which stay
  as written. `%00` in a path: 400.
- a blank value: `null` for `T?`, refused for a `string`, as for a query value.
- two actions on one address (also when only case or a last `/` differ): 501 (X009); ASP.NET: 500.

Stricter here: `%20` around a number with a route constraint (404), non-ASCII letters in another
case, a path with a `.` or `..` segment (also `%2e`): 404 here, ASP.NET takes the segment out.

### 2.15 Minimal APIs and top-level statements (X013, X014)
Each `MapGet`, `MapPost`, `MapPut`, `MapDelete`, `MapPatch` call, on the app or on a `MapGroup`, in top-level code or in a method, is a symbol (kind `endpoint`, id `path#MapGet "/x"~1`, or `path#Type.MapGet "/x"~1` inside a type; route text as written; `attributes` = its `MapGroup("..")` prefixes, outermost first; span = the call).

POC: **X013**. Register the route (prefixes joined, template rules of 2.13, verb as mapped) with a handler that only returns `Err(AppError::not_converted("BE-X013"))`. Never drop it, never call the C# handler. A route or prefix that is not a string literal cannot be registered: X009, and the symbol stays Manual. Two mappings with one verb and shape: one handler (2.13). The prefixes are read over the whole project (row 2818, `csharp/mapped.rs`), from the start-up code through the project's own helpers, groups passed as parameters and endpoint classes found by reflection; FastEndpoints classes are read the same way. A prefix or pattern that the source does not say is not guessed: the route is not registered and is listed as "this route could not be read" with the unknown part. A mapping that names a method is no function of its own. `MapIdentityApi<T>()` under a known prefix registers its ten addresses (POST register, login, refresh, resendConfirmationEmail, forgotPassword, resetPassword, manage/2fa, manage/info; GET confirmEmail, manage/info; from [ASP.NET Core 10](https://github.com/dotnet/aspnetcore/blob/release/10.0/src/Identity/Core/src/IdentityApiEndpointRouteBuilderExtensions.cs)): they answer 501, never 404, and are listed one by one, not counted as addresses of the source (row 2928). Other framework route sets (`MapOpenApi`, health checks and the like, or `MapIdentityApi` under a prefix that is not known), Razor Pages, MVC views and Blazor components are listed as "found, not converted". A check counts only for the group or chain it is written on.

Handler names are `map_{verb}_{words of the prefixes and the route}` (`MapGet("/todos/{id}")` is `map_get_todos_id`, `MapGet("/")` is `map_get_root`), with `_2` when taken.

Who writes them:
- `scaffold` routes every mapping in `src/conv_routes.rs` (handler part = the endpoint symbol). Step 7 replaces that file, once for the whole project, with `rustgen::router_file(plan, uses, controller_routes)`, which holds both sets; `routes_file` alone would lose the mappings. A mapping and a controller action of one verb and shape get the one 501 handler (X009). A handler part of a controller action must not reuse the method's symbol: the method already has its part, and two parts of one symbol stop the run.
- `scaffold` writes the top-level functions of the entry file into `main.rs`; those of any other file are written with that file.
- **Types declared in the entry file** go to `src/Program_types.rs` (`_2` if a source file or folder has the name), declared in `main.rs` and recorded per symbol in the name map; `Layout::types_path` is its path. `scaffold` writes it with empty types and a stub for each function; step 7 replaces it by writing that path from the entry file.
- Stubs made by `scaffold` name the source lines and, for a mapping, its `MapGroup` prefixes and route; they cannot quote the C# code.

A route template joins the prefixes and the route, empty segments dropped. Constraints are dropped, a default (`{page=1}`) is like `?`, and a catch-all also registers its parent. Not routed (X009, the handler stays): a parameter mixed with text, a literal brace, a segment starting `:` or `*`, a catch-all that is not last, a parameter with no name.

A top-level local function is a symbol (kind `function`): **X014**, stub `pub fn Name() -> AppResult<()>`. All other top-level statements are listed once per file with their lines (X014).

#### 2.15a Handlers that are methods (`rules/handlers.rs`, row 3006)
A mapping that names a **public static method** gets the handler `route_{Class}_{Method}`; the method itself is converted like any other. A lambda is still X013.
- **Return types** `IResult`, `Results<..>`, `Ok<T>`, `Created<T>`, `NoContent`, `NotFound`, `BadRequest`, `UnauthorizedHttpResult`, `Conflict`, `UnprocessableEntity`, also in `Task`/`ValueTask`. **Helpers** of `TypedResults`/`Results`: `Ok`, `NoContent`, `NotFound`, `BadRequest`, `Unauthorized`, `Conflict`, `UnprocessableEntity`, `Created(string, value)`. No problem body; a value is JSON, a string too; a null value writes no body.
- **Binding**: route (by name), else query, for `string`, `bool`, `int`/`long`, `Guid`; several values are joined with `,`; `T?` and a literal default may be missing, else 400 with no body; a constrained route value is 404. `ISender`/`IMediator` from the services; `CancellationToken` is dropped. A project class is the JSON body: 415 for another content type, else 400, with no body. Every other attribute or type refuses the handler with its code.
- **Answers**: `string` is `text/plain`; an object is JSON 200; nothing is an empty 200; HEAD on a GET is 405.
- **Stays closed** (the report says why): any check or filter on the mapping or its groups, `AllowAnonymous`, another attribute on the method, sign-in set up, a shared or conditional route, a walk of the code that is not clean.
- **Switch** `KARAN_REVIEWED_MINIMAL_API` is `false`: every such route answers 501 until karan-security has looked. Behind it too: the start-up gate takes a program that maps without controllers, and nested `MapGroup`.
- **Walk** (only while these handlers are judged): the result types above, in a file with `using Microsoft.AspNetCore.Http.HttpResults;`, and the helpers above of `TypedResults`/`Results` are known; a project type or member of the same name is read as the project's.
- Judge: `spikes/b2m` (43 same, 3 stricter, 0 more lenient, 31 refused, with the switch on). Stricter: `on=TRUE`, a `null` or repeated property of a body.

### 2.16 `#else` branches and `extension` blocks (X015)
The converter does not evaluate `#if` conditions. The first branch counts as compiled. What an `#elif` or `#else` branch declares has the modifier `#else`; members of an `extension` block have the modifier `extension`, and their receiver is the first parameter.
- Methods, constructors, accessors and top-level functions with `#else` or `extension`: **X015**, stub, never a hole. Unmarked declarations are named first; a name already taken gets the next overload name (`P_2`, W001).
- An `#else` controller action registers its route only if no unmarked action has that verb and shape.
- A route of a controller or action declared inside `#if` answers 501 (2.13).
- Types, fields, properties and enum members marked `#else` are not emitted when an unmarked one has the same name; else they are emitted as usual.

**Several programs in one solution** (2.13k, `csharp/hosts.rs`, row 2997). A program is a web,
worker or console project that holds its own `Program.cs`; test, Aspire and browser projects are
not programs. A program is built from its folder and the projects it reaches by
`ProjectReference`. With two or more, **one Rust app** is written, for the program with the most
routes that are not pages (controller actions beside `[ApiController]`/`ControllerBase`, `MapX`
and endpoint classes). Its steps, set-up methods, known statements, behaviours, registrations,
settings (`AllowedHosts`, port, database) are read over what it is built from, and it is
`main.rs`. Every other program is named in the report and its own routes stay closed. A file that
two programs use (a library with controllers) stays closed too: its route lists the steps of all
programs together, as before. Nothing is split, and the solution is judged as one, when no program
has more routes than the others, or when the references may not say all that is compiled: a
project inside another's folder or two in one folder; a `ProjectReference` that is not read or
not found; a `Compile Include`, `Import`, `Link` or `Reference` item or a shared project in a build file; a
`ProjectReference` in a `.props` or `.targets`; code that loads an assembly or adds an
application part. A step that a library writes outside a method the program calls (a filter or a
behaviour it registers) still counts for every program that references it: it only closes.

*A program in front* (row 3020). A login may be done by another program that forwards to the one
converted. **No route of the converted program opens**, and the reason names that program, when
another program (web, console, worker or Aspire host; test and browser projects apart) holds a
reverse proxy (`ReverseProxy`, `HttpForwarder`, `MapForwarder`, `Ocelot`, `Yarp`, `ProxyKit`,
`RunProxy`, `AspNetCore.Proxy`, `HttpProxyAsync`, in code or as a package), or answers requests
and can send one on (`HttpClient`, `HttpMessageInvoker`, `SocketsHttpHandler`, `WebRequest`,
`WebClient`, `RestClient`, Refit, gRPC client, `TcpClient`, `ClientWebSocket`), in its own files
or those of the projects it references. A comment with such a word closes too. An Aspire host is
asked for the proxy words in its own files only. When nothing in the folder closes so, but the
code reads forwarded headers (`UseForwardedHeaders`, `ForwardedHeaders`, `X-Forwarded-`) or a
JSON file has a `ReverseProxy` section or `Routes` with `Downstream…`, the report says so under
"Check these before you share". Not seen: a proxy set up outside the folder with no such sign,
and one inside a NuGet package of another name. A `Content`/`None` item that brings a `.json`
file or a pattern from outside the project's folder, or any item naming `appsettings` there,
stops the split: that file's `AllowedHosts` would be the program's own.

**What ASP.NET checks of a body** (2.13f, `rules/inputs.rs`). ASP.NET gives every property and
parameter of a reference type that is not marked `?` an implicit
`[Required(AllowEmptyStrings = true)]`
([Microsoft](https://learn.microsoft.com/en-us/aspnet/core/mvc/models/validation#non-nullable-reference-types-and-required-attribute);
`DataAnnotationsMetadataProvider` and `RequiredAttribute` of the .NET source). So a **missing**
value and **`null`** are refused; **`""` and white space are accepted** (no conversion to `null`
happens for a JSON body, only for form and query values). Value types are not required. A start
value that is not `null` covers a missing property, not a `null` one. With `[ApiController]` the
answer is 400 `application/problem+json; charset=utf-8` with `type`, `title`, `status`, `errors`,
`traceId`, the keys C# property paths (`Lines[1].Code`), level by level; an empty body or `null`
gives `""` and the parameter name. The generated handler checks this before anything else.

The route stays closed, with the reason, when: the controller has no `[ApiController]` (ASP.NET
then runs the action with the refused body) and the filter of 2.13h is not registered; the parameter is `T?`, renamed or also in the route;
the framework is not net8.0 to net10.0; nullable reference types are not shown to be on; a type has
a base class, a dictionary of objects, an object start value on a nested object, a required member
that is never read, or a required field. Options that change the judgement
(`SuppressImplicitRequiredAttributeForNonNullableReferenceTypes`, `SuppressModelStateInvalidFilter`,
`InvalidModelStateResponseFactory`, `AddProblemDetails`) are not read, so they close.

**A setter with code** is read only in these shapes: the getter returns the backing field (`T?`, no
start value); the setter stores `value`, `value?.Trim()` or either `?? ""` in it and then sets `bool`
properties (`[JsonIgnore]`, never read from the body) to `true`. A property the body names runs its
setter, also for `null`; one it does not name runs nothing, so missing and `null` differ. Names are
taken in any case, unknown ones ignored. Every other property of the class is `T?` or `bool` with no
start value, and the class has no base and no constructor. A validator reads such a property from the
backing field. A route with such a body opens only once the class also counts as readable.

**Each value of a body is read as .NET reads it, or refused.** `System.Text.Json` with ASP.NET's
web defaults, judged by the same calls on ASP.NET 10 (row 2909). Checked before the reader here:

| Type | Taken |
|---|---|
| whole numbers | a number, or text of digits (`"007"`; `+`/`-` only in a signed type); `-0` in a signed type |
| `double`, `float` | a finite number, or text `[+-]digits[.digits][e[+-]digits]` (`.5`, `5.`); no space, `NaN` or `Infinity` |
| `decimal` | a number, or such text; no `_` or `,` |
| `Guid` | `8-4-4-4-12`, either case |
| `DateTime`, `DateTimeOffset` | `yyyy-MM-dd[THH:mm[:ss[.f (1 to 16)]][Z\|±HH[:mm]]]`, offset within 14:00, the UTC instant within years 1 to 9999 |
| `DateOnly` | `yyyy-MM-dd`, from year 1 |
| `TimeOnly` | `H:mm` or `HH:mm`, `[:ss[.f (1 to 7)]]` |
| `char` | one UTF-16 unit |
| enum | by number, a number with a member of that value; with its own `[JsonConverter(typeof(JsonStringEnumConverter))]`, the member name as written |

Lists, sets and dictionaries are checked value by value. A body is also not read (same as broken
JSON) when: an object, list or dictionary is expected and another kind of value is given; a name is
written twice in one object; a name or text starts with `$serde_json::private::` (the value tree
here would read it as a number); it nests deeper than the 32 levels MVC reads. A byte order mark
is skipped, `text/json` is taken, a `charset` other than `utf-8` is 415. The route closes, with
the reason, for a dictionary whose key is not text, an enum with another converter or with an
attribute on a member, and a `TimeSpan`.

Refused where ASP.NET runs the action: a `DateTimeOffset` without an offset (.NET takes the
server's time zone), a `TimeOnly` as `3:4`, a `decimal` too small to hold (`1e-40`), an enum number
with no member, a named enum in another case or as a number, a `null` element of a list, a name
written twice (.NET takes the last), a UTF-16 body; in a route or query value, white space around a
number or `true`, `5%00`, `1,000`, `(guid)`; a path in another case (only as written and lower
case are routed) or with a last `/`. A body .NET cannot read is refused with 400 but with a short
body, not .NET's message; a wrong or missing query or route value answers 400 with the short body
(with the filter of 2.13h: as ASP.NET); 415 answers of an `[ApiController]` have no `type`. A
`DateTime` is written back as UTC with `Z`, where ASP.NET keeps one without an offset as it is.

A query value of `int` or `long` without a route constraint also takes `0x1F`, `#1F` and `&h1F`,
as ASP.NET binds them. `urn:uuid:`, `1_000`, `inf`, `NaN` and a number too large are refused in a
route or query value.

**Error handling middleware** (2.13d, `rules/errors.rs`). `app.UseMiddleware<X>()` is converted
when it is the first `app.Use..` call of the program, in a top-level statement under no condition,
and `X` is read in full: a primary constructor with `RequestDelegate`, `ILogger<X>`,
`IStringLocalizer<X>`; `Invoke` is `try { await next(context); } catch (Exception ex) { await H(..); }`;
`H` is `string? result;`, one `switch` on the exception, `ContentType = "application/json"` and
`WriteAsync(result)`. The sections read:

| Section | Answer |
|---|---|
| `case E x:` status `(int)x.Code`, `{ errors = x.Errors }`; `E(HttpStatusCode, object?)` through its primary constructor, no derived class | that status, the kept value (`null` if none) |
| `case ValidationException v:` 400 or 422, `errors = v.Errors.GroupBy(k).ToDictionary(..)`, `k` the property name or its last part with a lower-case first letter, with or without `Distinct()` | groups in the order first met, messages in order |
| `default:` 500, an optional log call, `errors = localizer[Class.CONST].Value` or a literal; last and once | 500 and the text; a localizer gives back the key only while the source has no `.resx`/`.resources`/`.po` file |

The generated router gets `conv_on_error` as its outermost layer. Errors of binding and of
functions that are not converted pass unchanged; a `ValidationException` whose failures were not
kept answers 501. Differences: non-ASCII and `<>&'+` are not written as `\uXXXX` (same JSON value),
and nothing is logged by the handler (the 500 is logged by the runtime). Anything else: the
middleware stays "not converted" and every route closed.

**Set-up methods of the project** (2.13e, `rules/setup.rs`). `builder.Services.AddX()` or
`AddX(builder.Configuration)`, and `app.UseX()`, count as understood when `AddX` is the only
method of its name, an extension of `IServiceCollection` (`UseX`: of the app), and every statement
of its body is one of: `AddSingleton`/`AddScoped`/`AddTransient` of project types with no
framework base (and `<IHttpContextAccessor, HttpContextAccessor>`, or a `typeof(..<,>)` pair);
`AddMediator`/`AddMediatR` with only the lifetime, the behaviour list and the assembly scan;
`AddLocalization(x => x.ResourcesPath = "..")`; `AddValidatorsFromAssembly*`;
`AddHttpContextAccessor`, `AddLogging`, `AddOptions`, `AddCors`, `AddAuthorization`,
`AddEndpointsApiExplorer`, `AddSwaggerGen`, `AddOpenApi` with no argument; another such method.
On the app: `UseHttpsRedirection`, `UseRouting`, `UseSwagger`, `UseSwaggerUI`,
`UseDeveloperExceptionPage` with no argument. One other statement, a branch included, and the
method is not understood: every route stays closed, and the list of each route names the method as
a "set-up method", with "data layer" or "login" where it registers a database context or
authentication.

A `using X = A.B.C;` alias closes every route, except one where `X` is written only inside
`AddValidatorsFromAssemblyContaining<X..>` in that file, and at least once: it names an assembly
there. `global using`, `using static` forms and an alias used anywhere else close.

**Statements of `Program.cs` known by their shape** (2.13g, `rules/startup.rs`). Each is accepted only as written here; one thing more and the statement closes the route and is named.
- `builder.Services.AddLocalization(x => x.ResourcesPath = "..")`.
- `builder.Services.AddSwaggerGen(x => { .. })`: every line one of `AddSecurityDefinition`, `AddSecurityRequirement`, `CustomSchemaIds`, `DocInclusionPredicate`, `SupportNonNullableReferenceTypes`, `SwaggerDoc`, `TagActionsBy` on `x`; arguments only make values (framework description types, literals, expression lambdas): no other call, no assignment.
- `app.Services.GetRequiredService<ILoggerFactory>().X()`: `X` is one method of the project that builds a Serilog console logger and calls `AddSerilog(log, dispose: true)`. The new app's log lines differ.
- `app.UseSwagger(c => c.RouteTemplate = "swagger/..{documentName}...json")`, `app.UseSwaggerUI(x => x.SwaggerEndpoint("..", ".."))`. **Named difference: the API description and its page are not served.**
- `if (builder.Configuration.GetValue("..", true|false)) { using var s = app.Services.CreateScope(); var db = s.ServiceProvider.GetRequiredService<T>(); await ..(db); }`: the last line is `db.Database.MigrateAsync` or a lone static method that only works on `db` and its locals. **Named difference: the new app never migrates a database.**
- `AddControllers().AddJsonOptions(o => o.JsonSerializerOptions.DefaultIgnoreCondition = JsonIgnoreCondition.Never)`: that is already [the default](https://learn.microsoft.com/en-us/dotnet/api/system.text.json.jsonserializeroptions.defaultignorecondition), so answers do not change. Every other JSON option (naming, null handling, enum as text, cycles, number handling, own converter) closes.
- `AddControllers(o => { .. })`: each line `o.Conventions.Add(new C(..))` of one of two shapes. (1) The route prefix class (`IApplicationModelConvention` that puts `new RouteAttribute(prefix)` before every controller selector with [`CombineAttributeRouteModel`](https://learn.microsoft.com/en-us/dotnet/api/microsoft.aspnetcore.mvc.applicationmodels.attributeroutemodel.combineattributeroutemodel)), token for token; the argument a literal or `builder.Configuration["K"] ?? "literal"` with no non-C# file of the project naming `K`. **Named difference: the setting `K` is not read; the literal is used.** (2) An `IControllerModelConvention` that only reads attributes and sets `ApiExplorer.GroupName`. A convention elsewhere in the project, or one line not understood: no prefix is applied and the routes are closed.
- `AddCors()` bare with one `app.UseCors(x => x.AllowAnyOrigin().AllowAnyHeader().AllowAnyMethod())` (`cors_any` in the runtime, after [`CorsMiddleware`](https://github.com/dotnet/aspnetcore/blob/release/9.0/src/Middleware/CORS/src/Infrastructure/CorsMiddleware.cs) and [`CorsService`](https://github.com/dotnet/aspnetcore/blob/release/9.0/src/Middleware/CORS/src/Infrastructure/CorsService.cs)): without `Origin` nothing; `OPTIONS` with `Access-Control-Request-Method` ends with 204, `Allow-Origin: *`, the asked method and headers; any other answer gets `Allow-Origin: *`. Named or no policy, named origins, credentials, a second call, `[EnableCors]`: closed.
- A static method of the project with the name of one of these framework calls: not accepted.
- `o.Filters.Add<F>()` in `AddControllers`, where `F` is the filter of 2.13h.

**The filter that answers a refused input** (2.13h, `rules/startup.rs`). `F` is accepted only when
it is the one class of its name in the project, token for token (local names aside; `errors` is the
JSON key and must be `errors`) an `IActionFilter` whose `OnActionExecuting` does nothing but: if
`!ModelState.IsValid`, copy every key with its error messages into a
`Dictionary<string, string[]>`, write `JsonSerializer.Serialize(new { errors })` (the file or a
global using means `System.Text.Json`) as `application/json` with status 422; and whose
`OnActionExecuted` is empty. It is added once, by its simple name, and it is the only global filter
of the project. Anything more, a second registration, another filter, `partial`, an attribute, a
second class of the name, a project type or static method named like a framework one: the route
stays closed.

With `[ApiController]`, ASP.NET's [`ModelStateInvalidFilter`](https://github.com/dotnet/aspnetcore/blob/release/10.0/src/Mvc/Mvc.Core/src/Infrastructure/ModelStateInvalidFilter.cs)
(order -2000) answers first, so the answer is that of 2.13f and the filter changes nothing.
Without it the action never runs with a refused input, and the answer is what the model state
holds:

- Every value bound from route or query is a key, with `[]` when nothing is wrong with it
  ([`SimpleTypeModelBinder`](https://github.com/dotnet/aspnetcore/blob/release/10.0/src/Mvc/Mvc.Core/src/ModelBinding/Binders/SimpleTypeModelBinder.cs)
  records each value it finds;
  [`ValidationVisitor`](https://github.com/dotnet/aspnetcore/blob/release/10.0/src/Mvc/Mvc.Core/src/ModelBinding/Validation/ValidationVisitor.cs)
  marks it valid and makes no entry of its own). A body adds keys only for its errors
  ([`BodyModelBinder`](https://github.com/dotnet/aspnetcore/blob/release/10.0/src/Mvc/Mvc.Core/src/ModelBinding/Binders/BodyModelBinder.cs),
  [`ParameterBinder`](https://github.com/dotnet/aspnetcore/blob/release/10.0/src/Mvc/Mvc.Core/src/ModelBinding/ParameterBinder.cs)).
- Order of [`ModelStateDictionary`](https://github.com/dotnet/aspnetcore/blob/release/10.0/src/Mvc/Mvc.Abstractions/src/ModelBinding/ModelStateDictionary.cs):
  level by level, shorter name first, then without regard to case. Text as `System.Text.Json`
  writes it (`'` is `\u0027`, all non-ASCII `\uXXXX`).
- A missing or blank `string`: `The q field is required.` A blank number or flag that is not `?`:
  `The value '..' is invalid.` One that cannot be read: `The value '..' is not valid.` (the quoted
  text is every non-empty value given).
- A content type that is not JSON, or a `charset` other than `utf-8`: 415 with nothing else
  ([`UnsupportedContentTypeFilter`](https://github.com/dotnet/aspnetcore/blob/release/10.0/src/Mvc/Mvc.Core/src/ModelBinding/UnsupportedContentTypeFilter.cs)).
- A body .NET cannot read: 422 with `"$":["The request body could not be read."]` and the
  parameter required. **Named difference:** .NET's message is that of its
  [reader](https://github.com/dotnet/aspnetcore/blob/release/10.0/src/Mvc/Mvc.Core/src/Formatters/SystemTextJsonInputFormatter.cs),
  and for a wrong value below the top its key is the path (`$.owner.age`), not `$`. The status and
  that the action does not run are the same.

Such a route opens only when each parameter is: a `[FromBody]` object, or a `string`, `bool` or
integer (or their `?`) from route or query. It stays closed for a header, a default value, another
name (`Name =`), a route segment that may be absent, `[FromRoute]` of a name that is not in the
route, a parameter named `action`, `controller`, `page`, `area` or `handler`, a body without
`[FromBody]`, and a body holding anything but text, flags, numbers, objects and lists or maps of
them (a date, `Guid`, `decimal` or `byte[]`).

Named differences: an integer written as `0x1F`, `#1F` or with a trailing NUL is refused (.NET
reads it); a request with a form content type to an action with parameters and no body answers 501
(ASP.NET would also take values from the form).

**Row 2921: database, login, read-through** (on since the security review:
`KARAN_REVIEWED_ROW_2921 = true`, `rules/setup.rs`; `KARAN_REVIEWED_LOGIN = true`,
`rules/auth.rs`, since its review at 33007ac, so a login that is read in full is
converted and routes that only read may ask for it; routes that write open only as
"Saving" says, row 3018). An address opens only when everything below holds for it; in doubt it
answers 501.

- *Database set-up method* (`setup/database.rs`): `this IServiceCollection,
  IConfiguration`; locals that are `??` chains of `configuration["k"]`,
  `GetConnectionString("n")` and a last literal; then one `switch` over such a
  local (`Trim()`, `ToLowerInvariant()` allowed) whose cases only hold
  `AddDbContext<C>(o => o.UseX(..))`, `AddScoped<Base>(sp =>
  sp.GetRequiredService<C>())`, `if (IsNullOr..) throw` and `break`, and whose
  `default` only throws. At start the new app compares the configured provider
  with the one it was built for and stops with a message when they differ.
- *Login set-up method* (`setup/login.rs`, links to the ASP.NET Core sources
  there): an allow list of statements, one `AddAuthentication(JwtBearer..)
  .AddJwtBearer(..)`, `OnMessageReceived` of the one shape that reads
  `Authorization`; no second scheme, claims transformation, policy provider,
  fallback policy, `Forward*`, `EventsType`, `Authority` or `Authentication`
  settings anywhere. Then `UseAuthentication` and a bare `AddAuthorization()`
  need nothing, and **every request with an `Authorization` header answers
  501**. `Authentication__` variables stop the start. The C# app also refuses to
  start on a missing or weak signing key; the new app does not check the key.
- *Read-through behaviour*: `Handle` starts with `if (request is Marker) {
  return await next(..); }`, marker one project interface, constructor takes
  contexts and loggers, no other member. A send of a request without the marker
  answers 501.
- *Reach walk*: with any of the three in use, every action is walked
  (`rules/public.rs`), and an address opens in one of two modes.
  - **A, login not converted** (switch `KARAN_REVIEWED_ROW_2921`): only an
    action the walk calls clean, and only for a request without
    `Authorization`.
  - **B, login converted in full** (also `KARAN_REVIEWED_LOGIN`): the caller is
    the verified one, so a walk that says only "reads who calls" does not close,
    for an address that answers `GET` only. That answer means: nothing on the
    way writes, the code was followed, and of the request only the caller is
    used (not headers, cookies, session, user or sign-in services). The walk
    keeps these apart: writing ranks above reading the caller, and unread code
    above both. Every other step of the list, the access of the route, and the
    conversion of its handler and all it reaches hold as for any route. The one
    class the walk does not read is the token writer of 2.17, and only where
    that section reads it whole: it is skipped by its file and place, never by
    its name. Without a converted login, or with any part of the writer not
    read, it is walked like any class.
  - A **write** closes unless it lands on something of the project (a local,
    this object, a value of the class): a member of a framework type, such as
    `CultureInfo.CurrentCulture`, is state of the process or the thread.
  - A name written with a `\u` escape or an unseen character, anywhere outside
    literals and comments, closes every route (2.13e).
  - A name the project may take from the framework is taken by an extension
    method however its `this` is written: the modifier is read from the syntax
    tree, and a C# 14 `extension` block closes too.
  - A **save hook** (a `SaveChanges` override or interceptor) closes in both
    modes unless the walk is clean: for an address that reads the caller it is
    not yet lifted, though nothing on its way writes.

**Statements written in `Program.cs` itself** (row 3009, `rules/setup/program.rs`; `KARAN_REVIEWED_PROGRAM` is
`false`: none of this is on until karan-security has reviewed it). With the switch on these are accepted, each only
as written here; the walk still decides every address:
- `AddDbContext<C>(o => o.UseSqlite|UseNpgsql|UseSqlServer(builder.Configuration.GetConnectionString("..")))`, the
  one registration of the project, with the provider of the data layer; a second lambda may only hold
  `MigrationsAssembly("..")`, `EnableRetryOnFailure(..)` and `CommandTimeout(n)` (the retry is not carried over).
- `Add{Singleton,Scoped,Transient}<I>(p => p.GetRequiredService<C>())` where `C` is a class of the project that is
  an `I`, and `..(typeof(I<>), typeof(C<>))`; both also inside a set-up method.
- `AddMemoryCache()`, `AddHealthChecks()` with nothing chained, `app.MapHealthChecks("..")` (not served: the report
  says so on the step).
- `AddAuthentication(JwtBearerDefaults.AuthenticationScheme).AddJwtBearer(..)` written inline: read and converted as
  in 2.17, or not accepted. A method of the project called `Count`, `Contains`, `GetString` or `Distinct` does not
  matter here.
- `AddCors(o => o.AddPolicy("n", p => p.AllowAnyOrigin().AllowAnyHeader().AllowAnyMethod()))` with `UseCors("n")`.
- `AddJsonOptions` lines that keep the default (`CamelCase`, case-insensitive, `JsonIgnoreCondition.Never`) or set
  `ReferenceHandler.IgnoreCycles`. **Refused:** `WhenWritingNull` and every other line.

## 2.14 Status codes and bodies (R013)
| C# | Output | Status |
|---|---|---|
| `return value;`, `Ok(value)` | `conv_runtime::ok(&value)` | 200 JSON; null is 204 [doc] |
| `string` or `string?` result | `conv_runtime::text(..)` | 200 `text/plain` [doc]; null 204 |
| `Ok()`, `void`, `Task` | `StatusCode::OK.into_response()` | 200 |
| `Created(uri, v)`, `CreatedAtAction`, `CreatedAtRoute` | `json(CREATED, &v)` + `Location` | 201 (W016) |
| `Accepted`, `NoContent` | status | 202, 204 |
| `BadRequest`, `Unauthorized`, `NotFound`, `Conflict`, `UnprocessableEntity` without value | `conv_runtime::problem(status)` | 400, 401, 404, 409, 422 (W003) |
| the same with a value, `StatusCode(n, v)` | `conv_runtime::json(status, &v)` | n |
| `Problem(..)`, `Forbid()` | `problem(500)`, `problem(403)` | W003 |
| `Content(s, type)` | body with that content type | 200 |
| `Redirect`, `RedirectPermanent` | `conv_runtime::redirect(..)` | **302, 301**. Never Axum's `Redirect` (303/307/308) |
| `...PreserveMethod` redirects | `redirect` | 307, 308 |
| unhandled exception, panic | `catch_panic` | 500 |

### 2.15a Requests sent through a mediator (R016)

| C# | Rust |
|---|---|
| `IMediator`, `ISender` (no project type of that name) | `conv_runtime::Sender`, which carries the request's `Scope`; a primary constructor parameter of this type is a field, and `conv_new` makes it |
| `class H : IRequestHandler<R, T>` (or `<R>`), the only handler of `R` | `impl Sender { pub async fn send_<path of R>(&self, message: R) -> AppResult<T> }` beside `H`; it is the only way to `H` |
| `await sender.Send(request, token)`, or `Send` returned as it is | `sender.send_<R>(request).await?` |

A `Send` whose result is kept without `await`, a request type with no or two handlers, or a
request passed as an interface is not converted (stub).

The method first runs the validators (below), then builds the handler from the scope (2.15b) and
calls it. Where the handler cannot be made it returns `not_converted` with the reason.

**Pipeline behaviours** (`rules/behaviours.rs`). One behaviour is written: the one that runs the
validators of the request and nothing else. It is known by its whole shape, never by its name:

- a class (only `public`, `internal`, `sealed`; no attribute, no base class) with two type
  parameters and `IPipelineBehavior<TRequest, TResponse>` as its only base; constraints only
  `notnull`, `IMessage`, `IBaseRequest`, `IRequest<TResponse>`;
- one injected `IEnumerable<IValidator<TRequest>>` (primary or plain constructor), kept as it is or
  copied into one field; no other member;
- `Handle`: make the context, validate every validator (`Validate`, or `ValidateAsync` under
  `Task.WhenAll`), collect `Errors`, throw `ValidationException` if there is any, return `next`.
  The whole body must equal one of the listed bodies after renaming what the method declares. One
  further statement, condition or argument is another behaviour.

Its registration is `PipelineBehaviors = [typeof(A<,>)]`, `x.AddOpenBehavior(typeof(A<,>))` or
`s.AddTransient/AddScoped(typeof(IPipelineBehavior<,>), typeof(A<,>))`, under no condition, all in
one method or lambda (so the order is the order written). The validators are added with
`AddValidatorsFromAssemblyContaining<T>()` or `AddValidatorsFromAssembly(..)` of one assembly,
with nothing else passed. A request has at most one validator, every class that validates is a
plain `AbstractValidator<T>`, and `IValidator` is named nowhere outside the behaviour.

The generated method builds the validator, runs `conv_validate`, and returns
`AppError::validation(failures)` (status 500, as an unhandled exception) before the handler is
touched. A request without a validator runs nothing.

It stops every send when a `.cs` file names `IPipelineBehavior`, `IStreamPipelineBehavior`,
`PipelineBehaviors`, `AddBehavior`, `AddOpenBehavior`, `AddStreamBehavior`,
`AddOpenStreamBehavior`, `PreProcessor`, `PostProcessor`, `IRequestExceptionHandler`,
`IRequestExceptionAction` or `MessageExceptionHandler`, or a handler or sender put in place of the
plain one (`<IRequestHandler<`, `typeof(IRequestHandler`, `<IMediator`, `<ISender`,
`typeof(IMediator`, `typeof(ISender`, `MediatorImplementationType`, `Decorate`), anywhere that is
not such a behaviour or its registration (a comment counts). Then every method returns
`not_converted("BE-X010")` and every controller that takes the sender keeps its routes closed. A
request whose validator cannot be written stops its own method and closes its routes. A
transaction behaviour is one of these: it needs the data layer.

### 2.15c Validators (FluentValidation, R019)

The constructor of a `public class V : AbstractValidator<T>` becomes `new` and `conv_validate(value, prefix, failures)`, all of it or nothing (X007 with the reason). Status needs review (W022: the texts are the library's English ones).

| Written | Condition |
|---|---|
| `RuleFor(x => x.A.B)` | properties that are read; a `null` on the way is `NullReferenceException` (500), only when a condition lets a rule run |
| `RuleForEach(x => x.List)` | each element in order, key `List[0]`; no list passes |
| `NotNull`, `NotEmpty` | `NotEmpty`: white space only for text, no element for a list, 0 for a number that cannot be null |
| `MinimumLength`, `MaximumLength`, `Length` | written numbers; UTF-16 length; `null` passes |
| `EmailAddress()` | one `@`, not first, not last; `null` passes |
| `Matches("..")` | only `^[set]` with `+`, `*`, `{n}`, `{n,}`, `{n,m}` or nothing, then `$` or `\z`; the set holds ASCII letters, digits, their ranges, `_ . @` space and `-` at an end; no options; `$` passes a last line feed, as .NET |
| `GreaterThan(n)` | a written number |
| `WithMessage(..)`, `WithName(..)` | a literal or a constant string of the project without `{`, `\` or `"`; `WithName` changes the text, not the key |
| `Cascade(..)`, `RuleLevelCascadeMode`, `ClassLevelCascadeMode` | `CascadeMode.Stop` or `Continue`; rule level stops a chain (in `RuleForEach` the whole rule, at its first failing element), class level stops after the first rule that failed |
| `SetValidator(new W())` | `W` itself written; `null` passes; not in a chain that stops |
| `When(c, () => {..})`, `Unless(..)` | no `Otherwise`; around rules only |
| `.When(c)`, `.Unless(c)` | every validator before it in the chain; with `ApplyConditionTo.CurrentValidator` the one before it |

A condition `c` is `x => ` `&&`, `||`, `!`, `== null`, `!= null`, `is null`, `is not null`, a `bool` property, `is { Flag: true }`, `string.IsNullOrEmpty` or `IsNullOrWhiteSpace`, on properties of the message; anything else keeps the validator unwritten.

Default texts take the name the library makes of the whole path (`UserName` is `User Name`, `User.Username` is `User Username`), ASCII names only, and not of a property with `[Display]` or `[DisplayName]`. `Must`, any other rule or statement, a project method named like a rule, `ValidatorOptions`, `LanguageManager` or a set culture: not written. Failure keys are the full path (`Model.Comment.Body`). They run where a validation behaviour is registered (2.15a).

### 2.15b Services: registrations, lifetimes, construction (R018)

**Read** (`csharp/rules/wiring.rs`): only `Add{Singleton,Scoped,Transient}<I, K>()` or `<K>()`
with no argument, on `services` or `x.Services`, in a top-level statement or a direct statement of
a project extension method on `IServiceCollection` that such a statement calls (nothing after a
`return`). **Not wired, and named:** a factory, an instance, `typeof`, a registration inside `if`,
a lambda or a method not called that way, and a service registered twice. **Closes all:** a
registration whose service cannot be read, `Scan`, `Decorate`, `ServiceDescriptor`, a third-party
container.

**An interface of the context** (row 3007, `data/layers.rs` `faces`): `IStoreContext` over the
`DbContext` of the data model is that context itself, registered as
`Add{Scoped,Transient}<I>(p => p.GetRequiredService<C>())` (or `GetService`, of the lambda's own
parameter and nothing more), or as `Add{Scoped,Transient}<I, C>()`. The second form makes a second
context object in .NET, so it is taken only where nothing in the program's data files saves.
**Not the context:** a singleton; a class in the line of the context with an explicit interface
member or a member marked `new`; an interface (or a base of it) that gives a member a body, or has
a base outside the project other than `IDisposable` and `IAsyncDisposable`.

**A generic repository** (row 3007, `data/generics.rs`): a generic class with one type parameter
that asks its context for `Set<T>()`, with the generic interfaces and classes it shares a base list
with. For each class of the project used as `T`, one ordinary class is made from the template's own
text (`Repository_Category`, `IRepository_Category`, and `RepositoryBase_Category` without the
interfaces where a class derives from it) and the rules for ordinary classes convert it.
`AddScoped(typeof(IRepository<>), typeof(Repository<>))` and the closed `<..>` form are read; a
closed registration wins over the open one. A call may leave out a `CancellationToken` at the end.
**Refused:** a partial, static or nested-type template; static state; `nameof(T)`; a member or
variable named like `T`; two methods of one name and parameter count; use of itself over a type
built from `T`; `T` that is no plain class of the project; a `T` that can still mean two classes (4.1,
asked at every use: all must mean one, and the made class writes it in full where the template's file
would not mean it); `T` with a
`new` member, an explicit interface member or an operator.

**`FindAsync`** (row 3026): `context.Items.FindAsync(..)` or `context.Set<Item>().FindAsync(..)`, values bare or in
`new object[] { .. }` or `[..]` (a token only after a list; after bare values it is one more key value and EF throws),
composite keys in the model's order. As EF: the tracked object of the key first, else the row the database has, else
`null`. An entity with a global filter is refused, so the difference between the two (no filter on a tracked hit) does
not arise. Refused: a body that saves (but for the loop shape of the writes), another tracked query before it in the
body, a value whose type is not the key column's (also a nullable one). The row found is not given to the tracker: it
is not one a later save writes.

**A predicate parameter** (row 3026): a `public` method `(Expression<Func<E, bool>> p [, CancellationToken t])` whose
whole body is one query of a context set with `p` in it once, as `Where(p)` or as the argument of `AnyAsync`,
`CountAsync`, `First..`, `Single..`; `Where`, `OrderBy..`, `Include..`, `AsNoTracking` as written. The query is written
at the caller, with the caller's lambda: locals and parameters are values of the caller. Refused: an argument that is
not a lambda (stored, combined, built), `p = null`, `p` changed or used twice, a `static`, `override` or `new` method,
a `virtual` one some class overrides (the classes made for each `T` are read too), two methods of the name that both take a function, a caller that saves or adds a
step to the call. Not built: `orderBy` function parameters.

| C# | Rust |
|---|---|
| a parameter or kept `readonly` field of a registered service | `std::sync::Arc<K>`: the one reference, as C# shares it |
| singleton | `conv_runtime::singletons().get(..)`: one for the program |
| scoped | `scope.get(..)`: one for each request |
| transient | a new one at each use |
| the class that serves a service, or a handler | `K::conv_make(&Scope)` |
| a controller | `conv_new(&Scope)`, a new `Scope` for each request |
| `_service.Method(..)` | `self._service.Method(..)?`; through the trait where the class's `impl` of it is written |

A class is **not made** (stub, with the reason) where: it has a field that is not `readonly`, or
`readonly` but not a value (a list, a map, another object), or an auto property ("a shared object
that changes"); its constructor does more than store its parameters; it takes what is not wired;
it is registered for two services; it needs itself; or it is a singleton that takes a scoped
service (ASP.NET refuses that; the lifetime is never widened). A body that uses such a service
stays a stub. A call is written only for a public method whose parameters are copied values.
The guards of 2.13 are judged first and are not changed by wiring.

**Ardalis specifications** (row 3028, `data/specifications.rs`; package 10.0.0, read by running it): a generic
repository over `RepositoryBase<T>` with only its constructor. Each call with a specification becomes the chain the
package runs, as one method of the made class: every `Where` joined with AND; `AsNoTracking`; `Include`/`ThenInclude`;
`OrderBy` then `ThenBy` (a second `OrderBy` throws in the package: refused); `Skip`/`Take` after ordering, a negative
value left out; `CountAsync` and `AnyAsync` take the conditions only. Also `ListAsync()`, `CountAsync()`, `AnyAsync()`,
`GetByIdAsync(id)`. `if (p == ..) { p = ..; }` before the query is read as a value. Left as written, with a note in the
report: `Search`, `Select` (`Specification<T, TResult>`), post-processing, caching, include strings, a subclass or
generic specification, other members, a condition around `Query`, a name that is not a parameter, a specification used
for anything but repository calls, a repository that does more than hand on its context, a repository or
specification declared in more than one part (row 3043). Paging without an order
is run as
EF sends it (W024); the query rules below do the same.

### 2.17 Login: tokens, passwords, access (rows 2910, 2914)

On (`KARAN_REVIEWED_LOGIN`, `rules/auth.rs`); it also needs `KARAN_REVIEWED_ROW_2921` (on),
which reads the login set-up method. Where the login is not converted no token or password code is
written, and where the login set-up is read a request with an `Authorization` header answers 501.
Routes that write open only as "Saving" below says (row 3018).

**What is written** when the set-up method, `AddJwtBearer` and the pipeline are all known:
`src/conv_auth.rs` with its crates; `conv_login_options()`, run at start, which reads the key (and
a setting used as issuer or audience) from the environment and `appsettings*.json` and stops when
it is missing or fails the app's own check; a check in front of each written handler, holding what
`[Authorize]` asks of it (none: a token that passes names the caller, any other request goes on as
nobody; `HEAD` on a `GET` route goes on to the 405). `[Authorize]` of the class, of its base
classes and of the action count, `[AllowAnonymous]` wins; an `override` action stays closed.
With a database the verified claims are set around the handler (`conv_db::SIGNED_IN`), which
`signed_in_claims` and `Caller` read; no header is read anywhere else. The walk of row 2921 reads
controllers without their lone `[Authorize..]` lists, which are enforced.
**Order:** `UseAuthentication` then `UseAuthorization`, each once; else login stays at 501.
**Not converted, login stays closed:** every event but the three below, a key
written in the source, policies and a fallback policy (`AddAuthorization` with options).

**How code is compared** (every shape of this section and of the start-up lines, 2.13g): by the
tokens of the syntax tree (`csharp/syntax.rs`). Comments and white space are no tokens; a literal
of any kind is one token with its exact text; words that run together are another program. The
declared types and methods that the writer, hasher, start-up and error-handler checks look up are
read with `@name` as `name`.

**Start check of the key**, by exact shape: `byte[] k;`, `try { k = Convert.FromBase64String(
configuration["X"] ?? ""); } catch (FormatException) { throw ..; }`, then optionally one `if` with
`k.Length < N || k.Distinct().Count() < M || Encoding.UTF8.GetString(k).Contains("..",
StringComparison.Ordinal) || Helper(k)` that only throws, `Helper` being the repeated-pattern loop
(its local names free, the one method of that name). The bytes are handed to the key and nowhere
else.

**`AddJwtBearer`** (`rules/auth_jwt.rs`): `AddAuthentication()`, `("Bearer")` or
`(JwtBearerDefaults.AuthenticationScheme)`, then one `AddJwtBearer(options => ..)`, once in the
whole project. Options: `TokenValidationParameters`, `MapInboundClaims`, `IncludeErrorDetails`,
`RequireHttpsMetadata`, `SaveToken`, `Events`. Parameters: `IssuerSigningKey` (a
`SymmetricSecurityKey` over `Encoding.UTF8.GetBytes` or `Convert.FromBase64String` of a setting or
a literal; or `credentials.Key`, `credentials` a local `new SigningCredentials(thatKey, HMAC)`
that is otherwise only kept by `services.Configure<T>(o => { o.X = name or text; })`, `T` having
`SigningCredentials` as an auto-property), `ValidAlgorithms` (the three HMAC ones), `ValidateIssuer`, `ValidIssuer`,
`ValidateAudience`, `ValidAudience`, `ValidateLifetime`, `RequireExpirationTime`,
`ValidateIssuerSigningKey`, `RequireSignedTokens = true`, `ClockSkew` (`Zero`, `FromSeconds`,
`FromMinutes`), `NameClaimType`, `RoleClaimType`. Events: only the `OnMessageReceived` that takes
the token after one word, and the `OnChallenge` that writes a fixed 401 body. **Closes:** every
other member or event (`Authority`), `CryptoProviderFactory`, a second scheme or cookie,
`JwtBearerOptions` or an authorization handler or claims transformation anywhere, a later change
of an object that was read, an assignment into `Configuration[..]`, and any other check of the app
that throws at start. A literal key is kept as its line only, and closes.

**`OnTokenValidated`** (`rules/auth_event.rs`), one exact shape, names and literals the project's:
take `context.Principal?.Identity as ClaimsIdentity`; `Fail` and return unless claim A is there
once, claim B once with value V, A starts with prefix P (ordinal) and the rest parses
(`NumberStyles.None`) to an `int` above 0; take the `DbContext` from `RequestServices`; `Fail` and
return unless `Set.AnyAsync(x => x.Key == number, RequestAborted)`. Anything else in the event, a
project type or extension with a name the shape means, or a set or `int` column the data model
does not read, closes login. Written as `conv_token_validated`, run after the signature and
lifetime checks and before roles: refused means 401 `Bearer error="invalid_token"` where
something is asked, nobody where nothing is, and 500 on a database error. A claim counted "once"
must be once in any casing and have the exact type.

**Claim types:** `FindFirst`, roles and the current user find the exact type (.NET 8 and later);
`RequireClaim` finds it in any casing.

**Password hasher** (`rules/auth_hash.rs`): the whole class by shape, names free: a
`PasswordHasher<object>` with `IterationCount`, make, check, and optionally the check of old rows
(value 64 bytes and salt 16, HMACSHA512 over password then salt with a literal key, answered
`SuccessRehashNeeded`). A project type named `PasswordHasher<..>` with one type argument closes,
however it is declared; a file that names it and does not parse counts as declaring it. The key
of the old rows is not copied: the new app reads the setting `PasswordHasher:LegacyKey`, and
without it an old row answers 501. `REPORT.md` names the source line and the setting.

**Token writer** (`rules/token.rs`): one class of the project by shape, names free: it takes
`IOptions<Options>`, implements one project interface (no base class), and its one method writes
a JWT (HS256) from one fixed claim of the source, `sub` (a prefix and a positive `int`), `jti`,
`iat`, issuer, audience, not-before and expiry. The options class is the exact shape with one
lifetime in minutes; issuer, audience and the signing-key setting (base64) come from the one
`Configure<Options>`, each a plain printable literal kept as it is, spaces included. The options
are named nowhere else: their declaration and one constant, that `Configure`, and the writer's
parameter and field. **Refused:** a second class of the shape, of the options name or of the
writer's name in its file, a claim name the payload already has, a project declaration or alias of
a library name the shapes rest on, `OutboundClaimTypeMap` anywhere, a `\u` escape or unseen
character in a name. No key is kept: the signing key is read from its setting.

**Registration of policies:** `AddAuthorization` at most once in the project, on the service
collection, not under a condition; `AuthorizationOptions`, `IAuthorizationPolicyProvider` or
`IAuthorizationHandler` anywhere closes.

**Token check** (`conv_auth::authorize`): HS256/HS384/HS512 only, the key at least as long as the
hash, `ValidAlgorithms`, issuer, audience, lifetime, `ClockSkew` (300 s where the source sets
none), required expiry, name and role claim types, `MapInboundClaims` with the framework's own
map, a token taken after another word (`OnMessageReceived`), a fixed `OnChallenge` answer. 401
`Bearer`, `Bearer error="invalid_token", error_description=".."` and 403 as JwtBearer writes them.

**Refused here although ASP.NET takes it:** a claim or header name written twice; `crit`; `exp` or
`nbf` as a string; padding or the standard base64 alphabet in a part; issuer or audience that
differ by a trailing slash. **Left out of the claims:** objects, lists inside lists, fractions.
A description with a character that does not belong in a header is not sent.

**Passwords:** Identity version 2 and 3 (PRF, rounds, salt and key length from the value),
constant-time compare; new values are version 3, HMAC-SHA512, the source's `IterationCount`
(100 000 otherwise). `salted_hmac_sha512` checks an own HMACSHA512(password then salt) value. No
other own hasher is known: it stays a stub. `bcrypt` and `argon2` are not approved.

**Access** (`rules/auth.rs`): `[AllowAnonymous]` anywhere opens; `[Authorize]` without roles or
policy asks a user; `Roles` is any of the names; several attributes all hold; `AddPolicy` with
`RequireAuthenticatedUser`, `RequireRole`, `RequireClaim`; `FallbackPolicy` where an action has no
attribute. `UseAuthentication` then `UseAuthorization`, each once. Everything else closes. A route
is written only with the plain `[Authorize]`, `Roles` and `[AllowAnonymous]`.

**Crates:** `hmac`, `sha1`, `sha2`, `pbkdf2`, `base64`, `subtle` (exact versions), `uuid` for
salt randomness. `jsonwebtoken` is not used: 12.0.0 needs a crypto backend (`aws_lc_rs` or
`rust_crypto`, or a provider written by hand); both features bring crates that are not approved.

**Closed, not converted:** cookie login, external providers, refresh-token storage, Identity's
sign-in screens, lockout, two-factor, asymmetric keys (RS/ES/PS), encrypted tokens.

## 3. Types and expressions

### 3.1 Types (R015)
| C# | Rust | C# | Rust |
|---|---|---|---|
| `int` | `i32` | `string` | `String` |
| `long` | `i64` | `char` | `char` (W009) |
| `short` | `i16` | `bool` | `bool` |
| `byte`, `sbyte` | `u8`, `i8` | `Guid` | `uuid::Uuid` |
| `uint`, `ulong` | `u32`, `u64` | `decimal` | `rust_decimal::Decimal` |
| `double`, `float` | `f64`, `f32` | `object`, `dynamic` (JSON only) | `serde_json::Value` |
| `T[]`, `List<T>`, `IList<T>`, `IEnumerable<T>`, `ICollection<T>`, `IReadOnly*<T>` | `Vec<T>` | `Dictionary<K,V>`, `IDictionary` | `HashMap<K,V>` (W008) |
| `HashSet<T>` | `HashSet<T>` (W008) | unconstrained generic `T` | `<T>`; constraints: X007 |

`IEnumerable` built lazily (LINQ, `yield`) is not lazy in Rust: hole or X007.

### 3.2 Numbers
| C# | Rust |
|---|---|
| `+ - * ++ -- += -= *=` on integers (default unchecked: wraps [doc]) | `wrapping_add`, `wrapping_sub`, `wrapping_mul`: `cargo build` rejects a constant overflow of the plain operator. `a += f()` reads `a` before `f` runs, as C# does. Numbers in a `let` are always typed, `100000L` is `100000_i64` |
| `CheckForOverflowUnderflow` `true` | `checked_add`, `checked_sub`, `checked_mul`, `checked_neg` with `.ok_or_else(\|\| AppError::internal("OverflowException"))?`. In a constructor or a start value, which return no error: a hole, or X007 |
| `CheckForOverflowUnderflow` `unknown` | integer `+ - *` and negation are a hole |
| `checked(..)`, `unchecked(..)` | not converted: a hole |
| integer `/` and `%` by a non-literal | `checked_div`/`checked_rem`, same `ok_or_else` with `DivideByZeroException` [doc: always throws]. Also covers `MIN / -1` [U]. Truncates toward zero like C# [U] |
| `decimal` `/`, `%` | `checked_div`, `checked_rem`. Overflow of `+ - *` panics to 500; C# throws [doc] |
| `1.5m` | `rust_decimal::Decimal::new(15, 1)` (no macro crate) |
| widening `int` to `long`/`double`/`decimal` | `i64::from(x)`, `f64::from(x)`, `Decimal::from(x)` |
| casts between number types | `as` (W010 if it can be out of range) |
| `Math.Round(x)` double (to even [doc]) | `x.round_ties_even()` |
| `Math.Round(d, n)` decimal (to even [doc]) | `d.round_dp(n)` |
| `MidpointRounding.AwayFromZero` | `d.round_dp_with_strategy(n, rust_decimal::RoundingStrategy::MidpointAwayFromZero)`; double `round()` |

### 3.3 Default values
`0`, `false`, `String` `""` (W013), `None` for `T?`, `Uuid::nil()`, `Decimal::ZERO`, empty collection, enum member 0, dates year 1 (2.11). An initialiser wins: `= "x"` becomes `default = "Type::default_Name"` plus that function, and `new()` uses it too.

### 3.4 Strings and formatting
| C# | Rust |
|---|---|
| `$"a {x} b"`, `+` with non-strings | `format!("a {x} b")`; `{` is `{{` |
| `bool` in text | `if b { "True" } else { "False" }` [U] |
| `null` in text | `.as_deref().unwrap_or_default()` |
| fieldless enum in text | `{x:?}` |
| `D5` | five digits, the sign before them as .NET does (`-42` is `-00042`); unsigned types `{:05}` (W010) |
| `F2`, `0.00` on **decimal** | round first, then format: `format!("{:.2}", d.round_dp_with_strategy(2, ..MidpointAwayFromZero))`. `{:.2}` alone **truncates** |
| `F2`, `0.00` on double | `{:.2}` (W010) |
| `N`, `C`, `P`, custom and date formats, `ToString` with culture | hole (W009) |
| `s.Length` | `s.encode_utf16().count() as i32` |
| `==` | `==` (ordinal in both [U]) |
| `IsNullOrEmpty`, `IsNullOrWhiteSpace` | `is_empty()`, `trim().is_empty()` (with `map_or(true, ..)` for `string?`); a body from the model with a weaker test is flagged (API.md, "LLM reply"). Both sides take the same white space [doc] |
| `ToUpper`, `ToLower` | `to_uppercase()`, `to_lowercase()` (W009) |
| `a.Contains(b)`, `a.Equals(b)`, and `Contains`, `StartsWith`, `EndsWith`, `Equals` with `StringComparison.Ordinal` | `contains`, `==`, `starts_with`, `ends_with` |
| the same with `OrdinalIgnoreCase` | both sides through `crate::conv_runtime::ordinal_upper`, one character to one character as .NET folds (W009) |
| `StartsWith`, `EndsWith` without a comparison, any culture comparison, `IndexOf`, `Substring`, sorting | hole (W009) |
| `map.ContainsKey(k)` | `map.contains_key(&k)`, case-sensitive; only for a dictionary of this class or function started with no comparer and not replaced by a constructor, else hole. A comparer assigned from outside later is not seen (W008) |

### 3.5 Static data (R017)
```rust
pub const Limit: i32 = 100;                                   // const
pub static Banned: std::sync::LazyLock<Vec<String>> =         // static readonly, never changed
    std::sync::LazyLock::new(|| vec!["root".to_string()]);
pub static Products: std::sync::LazyLock<std::sync::Mutex<Vec<String>>> =   // changed somewhere (W019)
    std::sync::LazyLock::new(|| std::sync::Mutex::new(Vec::new()));
// use: Products.lock().unwrap_or_else(|e| e.into_inner())  , never held across .await
```

### 3.6 Statements the rules convert (R016)
A get that only returns a field of its class is converted: `return Ok(self.f.clone());` (no `clone` for a copy type). `null` stays `None`; a list or object is a copy (W005).

Everything else is a hole: `return` of a literal, name, member or one operator expression; assignment and compound assignment; local declaration with `new` or a literal; `if`/`else`; `foreach` over a list (a written item type converts each item by widening; a narrowing one is a hole) with no mutation of it, also not through a method that changes `self` (W005 when the items are objects or lists); call to a project method with a certain signature; `throw new`; result helpers of 2.14; `await` of a project call. LINQ, `switch`, `try`, lambdas, `using` statements and local functions are holes. A local function stays inside its method body (top-level ones: 2.15).

Source nested deeper than 48 levels (a sum of hundreds of terms, a long member chain) is a hole, a written type over 500 characters has no mapping (X008), and a `Program.cs` whose tree is over 200 deep closes every route: the converter must not run out of stack.

## 3.9 Packages (step B0)

Every `PackageReference` and `GlobalPackageReference` is looked up in one table (`conv-backend/src/csharp/packages.rs`): a Rust crate with its licence, own runtime code, not needed (build, tests, developer host), or no equivalent. A package that is not in the table is listed as no equivalent. The table is a statement of intent: a mapped crate or own code that is not written yet is said so in the effect, and no crate is added to the new project by it.

## 3.10 The database (row 2901)

- **Model:** read from the source only (`csharp/data`): `DbContext` and `DbSet<T>`, attributes, EF Core's conventions, `OnModelCreating` and `IEntityTypeConfiguration<T>`; owned types, shadow foreign keys, delete behaviour, unique indexes, enum and UTC converters, global filters (kept as written).
- **Not certain:** anything not understood marks the entity with the reason: many-to-many without a join class, one-to-one with no clear dependent side, unknown calls, attributes, converters or base classes, the tables of ASP.NET Identity. Nothing may be generated for such an entity.
- **Dialect:** from `UseSqlite`, `UseNpgsql`, `UseSqlServer`. More than one: the default the build takes (`#if` with `<DefineConstants>`, or `?? "name"` before a `switch`); else none.
- **Module:** `src/conv_db.rs` and its crates (`sqlx`, or `tiberius` with `bb8-tiberius`, exact versions) are written only for a certain dialect and at least one certain entity. It is fixed text of the writer; the safety check takes it only unchanged, byte for byte. It never creates, changes or migrates a table.
- **Proof:** `cargo test -p conv-backend` compares the model with schema text EF Core made. Engines: `cargo test -p conv-backend --lib rustgen::data -- --include-ignored` (PostgreSQL also needs `CONV_TEST_PG`, a .NET connection string of a throwaway server). SQL Server: compiled only.

## 3.11 The injected DbContext and read queries (row 2905)

- **Context:** a constructor that takes a `DbContext` of the data model is built. The value is `conv_db::Context<C>`, one per request scope (EF's scoped context): address read and session opened at the first statement. A second statement while one runs is an error, as in EF. A singleton that takes a context stays a stub.
- **Address:** the argument of `UseSqlite` / `UseNpgsql` / `UseSqlServer`: `GetConnectionString("n")`, `configuration["key"]`, a local set once, `??`, a literal fallback, asked in the source's order. Design-time factories are left out. Any other shape, two different addresses, or lazy loading proxies, a command, connection, materialization or query interceptor, or `ReplaceService`: no query is written.
- **Queries (awaited `*Async` only):** `context.Set` with `AsNoTracking`, `Where`, `OrderBy[Descending]`, `ThenBy[Descending]`, `Skip`, `Take`, `Select(x => x.Column)`, ending in `ToListAsync`, `AnyAsync`, `CountAsync`, `First[OrDefault]Async`, `Single[OrDefault]Async` (predicate and `CancellationToken` accepted).
- **Conditions:** `&&`, `||`, a required `bool`, `!`, `==`, `!=`, `<`, `<=`, `>`, `>=` between a column and a value of the body (`int`, `long`, `bool`, `string`, `Guid`; order comparisons on integers only). Values are always bound.
- **Null, as C# and EF:** `== null` is `IS NULL`; a value that may be null is asked at run time; `!=` on a nullable column adds `OR column IS NULL`.
- **Stays a hole:** every other operator; client evaluation; `Count`, `Any`, `First`, `Single` or `Where` after paging; `!(a < b)`; an uncertain entity or one with a global filter; a converted or enum or owned value; `DateTime` with no converter outside PostgreSQL (EF gives no kind); decimal or double order on SQLite; a second tracked entity query in one body; `SaveChanges` and every write.
- **Paging without an order** (row 3039): sent as EF sends it, `LIMIT`/`OFFSET` on SQLite and PostgreSQL, `TOP` or `ORDER BY (SELECT 1) OFFSET` on SQL Server; the report names the function (W024).
- **Differences from EF's text:** column order in the list; on PostgreSQL the alias is quoted. Rows are the same (`spikes/b2q/run.sh`).
- **In memory:** `list.Select(x => ..).ToList()`; `rows?.Select(..).ToList() ?? new List<T>()` where `rows` came from `ToListAsync`.

**Added by row 2913** (proof: `spikes/b2q/run.sh`, SQLite and PostgreSQL same as EF):

- `Include(x => x.Nav)` of a list or a single row, and `ThenInclude` of a single row under a list. One statement with joins, as EF writes it: the root is limited first when a list is joined; the order is the query's, then every key in the join order without its last column. One object for one row.
- A navigation back that EF fills by itself must be out of JSON (on itself or on the list that holds it) and not read in the body.
- A tracked query also links rows loaded for another reason. Where such a link is in JSON, the body is written only if the root is used as `v == null` or `v.Other`; otherwise a stub.
- Not written: `ThenInclude` of a list or under a single row, a filtered `Include`, `Include` with `Count`/`Any` or `Select`, a one-to-one from the principal side, a second tracked entity query.
- `byte[]` columns are read. A member left out of JSON that is an optional value or a list no longer stops serialisation of its class.
- `if (x == null) throw/return` followed by `x.Member`: from there `x` is the object (also `x is null`). `if (x != null)` is not narrowed.
- `x.Member` may be moved out of a local the body owns and does not read again; the rows of a query are owned.
- A public `const` string, number or bool of another class of the project.
- Not built: relations in `Where`/`OrderBy`, `Contains`, computed members, `IQueryable` extension methods, all writes.

**A query chain of the project (row 2919).** An extension method with one
parameter `this DbSet<T>` or `this IQueryable<T>`, returning `IQueryable<T>`,
whose body is only `Include`, `ThenInclude`, `OrderBy`/`ThenBy` (also
`Descending`) of one member and `AsNoTracking`, is read in place where it is
called. A `DbSet` chain only as the first step. A name that two extension
methods have, or any other step (a `Where`, a filtered `Include`, a value),
leaves the body a stub. The method itself stays as it was (a stub).

EF orders an `Include` of two lists by only part of the last list's key, so
the order of that list is the database's in EF too.

**Computed members (row 2919).** A class with get-only computed properties gets
a written-out `Serialize`: members in the order the C# declares them, each
computed one from its getter. It is never read from a request. A computed
property with a `set` leaves the class not serialisable. Getter shapes added:
`list?.Count ?? 0`, and `[.. list.Where(x => x.M is not null).Select(x => x.M!)]`.
`v.HasValue` of a local `int?` (and the like), and `v.HasValue && test` where
the test reads `v.Value`.

**A method that changes a list given to it (row 2919).**
`static void M(this IEnumerable<E> list, ..)` (also `List`, `IList`,
`ICollection`) whose body is one `foreach (var x in list)` of `x.Member = ..`
takes `&mut Vec<E>` and changes the objects where they are. It is called as
`new[] { x }.M(..)` or `list.M(..)` on a local the body owns; the object is the
caller's own afterwards. A use of `x` before the call other than reading a
member or testing for `null` leaves a stub (a copy would not change).

## 3.12 The current user, Mapperly mappers, `Any` in memory (row 2919)

Only where the project has a database.

- `IHttpContextAccessor` in a constructor is `conv_db::Caller`: the claims of the request, taken when it is made. It is refused in a singleton.
- One method shape reads them, matched whole (only the claim name, the prefix and the local names may differ): `var s = a.HttpContext?.User.FindFirst("c")?.Value; return s is not null && s.StartsWith("p", StringComparison.Ordinal) && int.TryParse(s[n..], NumberStyles.None, CultureInfo.InvariantCulture, out var id) && id > 0 ? id : null;` with `n` the length of `p`. Any other use of the accessor is a stub.
- The claims come from `conv_db::signed_in_claims(scope: &Scope) -> Vec<(String, String)>` and nowhere else. It gives the claims of a token that passed every check (2.17), else none; `Caller` reads them at each call.
- A `[Mapper]` class (no option, no base, only `partial` methods, `using Riok.Mapperly.Abstractions;`, no `MapperDefaults` in the sources): `partial T Name(S x)` copies each public member of `T` from the public member of `S` of the same name and the same written type, a value or `string`, also with `?`. `[MapperIgnoreSource(nameof(S.X))]` and `[MapperIgnoreTarget(nameof(T.X))]` are read; an ignored target keeps its start value. Any other attribute, a member with no match, a constructor, record, base class or `partial` on `S` or `T` is a stub. The caller hands the mapper a copy.
- `list.Any(x => test)` on a list the body holds, where the test cannot fail or wait.
- A `CancellationToken` at the end of an injected method is not part of the call; only the token handed in may stand there.
- A tracked `Include` whose rows EF would also link back is allowed where the result is only compared with `null` or asked `v.List.Any(..)`, and the body never reads the linking property.
- A registration written with the end of a namespace (`Features.Mapper`) is found where only one type ends so.

## 3.13 Queries built step by step, projections, stub getters (row 2919)

- `var q = context.Set.AsNoTracking();`, then `q = q.Where(..)` (also inside `if`), then `q.CountAsync()` or
  `q.OrderBy..Skip..Take.Select(x => new T { .. }).ToListAsync()`. One statement per path, fixed text parts, values bound.
  Refused: a step in a loop, a step whose values are assigned anywhere, a step with no later read, a list without an order or `Select`.
- Conditions on other tables: `x.Nav.Any(..)`, `context.Set.Any(..)`, `x.Nav != null`, `x.Nav.Column == value`
  (a null value also matches a missing row), `y.Column == x.Nav.Column` (column not nullable). Only `==` and `!=` as listed.
- Projection members: a column, `x.List.Count`, one `x.List.Select(y => y.Text!).ToList()`, `Any`, `v != null && Any`,
  `x.Nav == null ? null : new U { .. }`. The list keeps the database's order, as in EF.
- A class with a computed property whose getter is a stub is not written as JSON, so nothing calls the stub
  through its serialiser. Not covered: a converted getter that itself calls a stub.

## 3.14 Saving (row 2920, first slice)

A body with `SaveChangesAsync` is taken only where every tracked object can be followed; else it is a stub and the old app serves it.

- Tracked: one row read with `FirstAsync` or `SingleAsync` into a local (no `Include`); the same with `FirstOrDefaultAsync` or `SingleOrDefaultAsync` when `?? throw` follows, or the next statement only throws where the row is null; and new objects given to `Add` or `AddRange` in a statement of the body itself.
- `UPDATE` holds only columns that are assigned in the body and differ from the value read. None: no statement.
- `Add`: `INSERT`, the numbered key read back into the object. `Remove` of the loaded row: `DELETE`; children are left to the database.
- Order: what a foreign key needs first, else table name, removed, changed, added, order of adding. One `SaveChanges` is one transaction.
- A changed or removed row that is not there: `DbUpdateConcurrencyException`. A refused statement: `DbUpdateException`.
- `using var t = await context.Database.BeginTransactionAsync()` with `CommitAsync` or `RollbackAsync`; every `return` after it follows one of them. SQLite always begins serializable, as Microsoft.Data.Sqlite does.
- One override of `SaveChangesAsync(CancellationToken)` is taken, matched token for token (`data/save_hook.rs`): call the base; catch `DbUpdateException` when the inner error is SQLite 2067/1555 or SQL Server 2601/2627; look for the first name of a fixed list after fixed prefixes in the message; none: `throw`; else throw the project's error `(HttpStatusCode, name in lower case, constant)`. On PostgreSQL neither type matches, as in C#, so the plain `DbUpdateException` stays.
- Refused for a whole context: any other override of `SaveChanges` (also in a derived context), an interceptor, a save event, `ChangeTracker` (except comparing `Entries().First(..).State`) or no-tracking settings, automatic-transaction settings, retry on failure, lazy-loading proxies.
- Refused for an entity: not certain (defaults, computed, concurrency tokens), a key EF makes before the insert (GUID, HiLo), `[Timestamp]`, `[ConcurrencyCheck]`, `[DatabaseGenerated]`.
- Refused for a body: a save with nothing tracked and no change of its own (the changes were made elsewhere), a second tracked query, `Include`, an `OrDefault` row used with no such throw, navigation use, a key assigned, one key added twice or removed and added, a date not proven UTC (not SQLite), a call that could reach the context, `try`.
- One copy per read, so a change EF would store later is refused where this body does not store it. In a project that saves, a body that sets a stored column or navigation (or calls `Add`, `Remove`, `Clear` and the like on a collection navigation) is a stub unless the object is new here (made, mapped, `AsNoTracking`) or is tracked by this body and a later `SaveChangesAsync` follows with no `return` or `throw` between. The same holds for a list-changing method (2.x) that sets a stored column, and for an entity's own method. A property EF does not store may still be set.

## Saving: when a write may open (row 3018)

On since karan-security's review (`KARAN_REVIEWED_SAVING = true`, `rules/saving.rs`; row 3005). A
route that writes opens only when the project's one certain database is in `OPEN_DIALECTS`:
**SQLite and PostgreSQL** (rows 3005 and 3019). A SQL Server project, and a source whose database is not certain, keep
every write closed; the reason of the route says so. A source that can use several providers and
names one as its default is judged by that default, which is what the new app is built for.

`REPORT.md` lists each open address that changes data under "Check these before you share": who
may do it was carried over from the source, **not proven**. An address whose converted code reads
who calls without using it is a stub, and says that.

## 3.15 Removes through the change tracker (row 2920, slice 1 of the saving design)

A body whose one tracked query has `Include` uses the tracker of `conv_db` (the older rules of 3.14
do not follow that row as well).

Taken: one `await ctx.Set.Include(..)[.ThenInclude(..)].First[OrDefault]Async(..)` into a local;
`list.FirstOrDefault(x => x.Number == value)` of a list of it, with `?? throw`; `row.Navigation?.Number`;
`==`/`!=` of two `int?`; `ctx.Set.Remove(row)` as a statement of the body; one
`await ctx.SaveChangesAsync(token)`, after which only a constant or `Unit.Value` is returned.

Run time: a removed row takes the loaded rows that cascade with it; deletes run level by level,
inside a level by table name then key (spikes/b2wo); more than one delete is one transaction, and
inside an open one a savepoint; each delete must change one row (`DbUpdateConcurrencyException`);
any error rolls the save back and leaves the tracker as it was.

Refused: an entity of the context that is not certain; a context with an override other than
`OnModelCreating` and the recognised `SaveChangesAsync`; `AddDbContext` calling anything but
`UseSqlite`, `UseNpgsql`, `UseSqlServer`, `GetConnectionString`; a type overriding `Equals` or
`GetHashCode`; a table with a schema; a loaded dependent of a removed row that does not cascade
(EF sets null or throws); string keys that would decide the order (culture order, at run time);
loops (but the asking `for` below), `try`, `using`, a second query, any other use of the context.

Service call in a saving body (for security review, `data/service.rs`). The class is declared once
and read whole from the syntax tree; anything not named here refuses it. Members: the
`IHttpContextAccessor` it keeps (primary constructor, field, or a constructor that only stores it)
and methods without attributes. Base list: interfaces of the project that hold no code, never a base
class. Body: `var` locals, `return`, `if`, operators, literals; `HttpContext.User.FindFirst(x)?.Value`
and `.Identity.Name`; `Length`, ranges and `StartsWith(x[, StringComparison.X])` of such a string;
`int`/`long` `TryParse` and `Parse`; `string.IsNullOrEmpty`; its own methods, read the same way. A
project declaration named like one of the framework names it may say refuses every class. The class
is also the one registered for the type, and the method is declared on it.

Assigned columns (`rules/translate/edit.rs`): `row.Column = value;` on the root of the tracked query,
before the one save and in a body with no `Remove`, is written through the tracker: the row is kept as
loaded, then `set`, or `set_unique` for a column of a unique index (chosen from the model only).
Refused: a key, foreign key or alternate key column, a navigation, a compound assignment.
`context.ChangeTracker.Entries().First(x => x.Entity == row).State == EntityState.Modified`, asked of that
root before the save, is the tracker's `modified`. Every other question of `ChangeTracker` is refused.
`for (var i = n; await ctx.Set.AnyAsync(..); i++) { x = ..; }` (the loop of 3.17's create) may stand
before the save: it only reads, and its body only assigns locals.

A list the body holds (`rules/translate/listed.rs`, any body, not only a saving one): `Where`,
`Select`, `OfType<string>` and `Distinct` (text only, ordinal), from a list, `list ?? []` or `?:` of two
such, ended by `ToArray` or `ToList`. Only values come out (text, whole numbers, `Guid`, `bool`), so no
row is copied. A lambda may not call, assign, fail or wait. `x.M!` is taken only right after
`Where(x => x.M is not null)`. Refused: a chain kept without its end, another comparer, a project with a
method of one of those names. A call of one of these names on what is no field does not count as a
call that could reach the context at a save.

Beside the tracked `Include` query (row 3014): `ctx.Set.AddRange[Async](list.Select(x => new T { K = x }))`
over strings, before the one save. `T` is no class of the query, `K` is its only column and its key, text,
given by the program, with no parent; SQLite or PostgreSQL. A key already tracked answers
`InvalidOperationException`, as EF's `AddRange` does, and nothing is saved. The save is `save_ordinal`
(DECISIONS 24), so only inside the proven transaction. Anything else refuses.

## 3.16 Several tracked reads, then `Add` or `Remove` (row 2920, slice 2 of the saving design)

Taken: two or more `var x = await ctx.Set..First[OrDefault]Async(..)` without `Include`; then, as
statements of the body or of one `if` of the body with no `else`, `x = new T { .. }` followed at once
by `ctx.Set.Add(x)` / `await ctx.Set.AddAsync(x, token)`, or `ctx.Set.Remove(x)`, and one
`await ctx.SaveChangesAsync(token)`. After the save only reads without tracking;
`x = await ..AsNoTracking()..` makes `x` another object from there on.

Until then a tracked local is only asked for its columns or for null, or given to a navigation of the
new row. The new object sets every column, by the property or by a navigation; its key has more than
one column (the database numbers none of it).

Run time: each row read is one tracked object per key, and a second read of it gives the values it
already has. A navigation is the id of that object; on a new row the navigation gives the foreign key.
A key already tracked fails the save. `Remove(null)` throws. A save of both inserts and deletes is
refused.

Refused besides 3.15: `Include` on one of these reads, a navigation of a tracked row, a change of a
tracked row, a tracked read after the save, two saves, a loop or `switch`, a table the override of
`SaveChangesAsync` looks for, a service that may reach the context and is not one of 3.17.

## 3.17 A service that reads through the context after the save (row 2920)

In a body of 3.16, a call that stands after the save may go to a service holding the same context
when all of this holds (`data/reader.rs`, `translate/tracker.rs::reads`); anything else refuses.
RealWorld's `ProfileReader` is one, so follow add and follow delete convert.

- The registered class is declared once and holds only primary constructor parameters: one context
  (the handler's), services of 3.15, and `[Mapper]` partial classes with no state and no method body.
- Each method is a block of: `var x = ` a read, or a call on one of those services or mappers;
  `if`/`else`; `throw new T(..)`; `return` an untracked object or `new T(..)`; a value set on an
  object read without tracking.
- A read is `FirstOrDefaultAsync(p => p.Member == value)` on a `DbSet`, with `AsNoTracking`, or
  tracked with `Include` of collections. A tracked local is only asked `is null` and
  `local.Many.Any(p => p.Key == value)` with `Key` a key column of the included rows: after a save
  the tracker and the database agree on those, and on nothing else is it asked.
- Nothing writes. No project method is named `Include`, `AsNoTracking`, `FirstOrDefaultAsync` or
  `Any`, and there is no `extension` block.
- Every method of the service, of what it calls and of its mappers is converted; a stub among them
  refuses the handler (the save would stand and the answer would not).

Not copied: the transaction of a pipeline behaviour around the handler. The save commits by itself.

## 3.18 A new row with a key the database numbers (row 2920)

In a body of 3.16. RealWorld's comment create converts by it.

- The object is declared, `var x = new T { .. };`, and the next statement is its `Add`. From there to
  the save only writes stand, all in the body itself.
- The one key column is numbered by the database and is not set. It is left out of the insert, read
  back (`RETURNING`; `OUTPUT INSERTED` on SQL Server, compiled only) and put into the object with the
  foreign keys its navigations gave, after the save.
- `row.List.Add(x)` of a tracked row gives `x` that row's key. One key with two navigations refuses.
- The tracked read may have `Include` (no `ThenInclude`) when nothing is removed; the rows of the list
  are read and not tracked.
- The object is answered as it stands. A navigation between tracked classes that EF would fill and
  that is in JSON refuses, as does such a list.
- `DateTime.UtcNow` in a tracked body is cut to 100 ns, what .NET holds.

## 3.19 String calls with .NET's meaning (row 2920)

`translate/strings.rs`; values from .NET 10 in `strings_values.txt`. RealWorld's `GenerateSlug` converts by it.

- `ToLowerInvariant()`: simple case mapping, one for one; U+0130 stays. Unicode versions of .NET's
  ICU and of Rust may differ for newly added letters.
- `Trim()`: white space as both define it. `s[..n]`: UTF-16 units; half a surrogate pair becomes
  U+FFFD; `n` out of range is an error, as in .NET.
- `M().Replace(input, "text")` where `M` is a `[GeneratedRegex("..")]` method of the same class with
  no options: one class `[..]` / `[^..]` of ASCII characters, ranges and `\s`, or one such character,
  with or without `+`. The replacement holds no `$`. `\w`, `\d`, `.`, anchors, groups, sequences and
  every other pattern are refused: no exact form without a regex crate.
- A `string?` parameter is narrowed by `if (x is null) return ..;` when it is lower-cased afterwards.

Order of string keys (DECISIONS 24): ordinal order is allowed for inserts of one table and state with
no database-generated value, no trigger or save hook that sees the order, inside one transaction,
because the saved rows are the same; the order in which a later read without ORDER BY returns them may
differ on PostgreSQL (mixed case, accents, signs, or a culture that moves letters such as da-DK). Each
function that saves this way is named in REPORT.md (W023). Every other case refuses the handler at conversion time (3.20).
Deletes of one table that differ only in a string key may be written in ordinal order under the same
conditions (row 2986). With two or more rows gone the concurrency exception may list other entries, so
a handler that reads `ex.Entries` is refused. On PostgreSQL another writer that locks the same rows in
another order, such as the old app running beside the new one, can deadlock with this one: the database
ends one of the two with an error and nothing is half saved. No translator asks for ordinal deletes yet.
The transaction step itself is not part of this rule: until it is converted, such routes stay closed.

## 3.20 A handler that finds or adds rows in a loop, as RealWorld's article create (row 2920)

`translate/loops.rs`, only in a tracked session. Each shape is read whole; anything else in it refuses.

- `foreach (var x in list)` over strings, also `(a ?? []).Distinct(StringComparer.Ordinal)`, whose
  block is exactly: `var t = await ctx.Set.FindAsync([x], token)`; `if (t == null) { t = new T { Key = x };
  Add or AddAsync; await ctx.SaveChangesAsync(token); }`; `list.Add(t)`. `list` is a `new List<T>()`
  that only this loop fills. The key is one string the program gives. `FindAsync` asks the tracker
  first, then the database.
- `for (var i = n; await ctx.Set.AnyAsync(..); i++) { x = ..; }` with a literal `n`, and a block of
  assignments that call nothing. The query is asked again on every turn, as in C#.
- `await ctx.Set.AddRangeAsync(list.Select(x => new T { A = added, B = x }), token)` over the list of
  the loop: each navigation is `x` or the one numbered row added before, and they give every column.
  The rows are put into the new row's list in `Add` order (EF's order); that list is out of JSON, no
  member of its class asks the new rows for a navigation, and only `return` follows the save.
- Rows of one table that differ in a string key are written in ordinal order (DECISIONS 24,
  `save_ordinal`) only when proven: a registered pipeline behaviour of exactly RealWorld's shape begins
  the context's transaction before every request that is no marked one (`data/transaction.rs`), the
  handler is such a request's, and no file names a trigger or an interceptor. A trigger made in the
  database outside the source cannot be seen.
- The context's `SaveChangesAsync` override (the one shape of `data/save_hook.rs`) answers a unique
  index from every tracker save (`take_unique`); on PostgreSQL the override catches nothing, as in C#.

## 3.26 Account handlers: login, registration, one's own user (row 3025)

Every part is behind `KARAN_REVIEWED_ACCOUNTS` (`rules/accounts.rs`, shipped off): off, the generated
code is the same as without these rules.

- A property whose getter only returns a field (`=> _x;`) is read as that field.
- `a ?? throw e` where `a` is no database read: the value, or the answer of `e`.
- `[]` where a list or array is expected: a new empty one.
- `string?` compared with `string?` by `==` or `!=`: ordinal, `null` equals `null`.
- The hasher (by its shape, row 2914) only reads its arguments, so it takes copies. A `string?`
  that is `null` where it asks for a `string` ends the request with a 500, as .NET throws there.
- A tracked row may be handed to a converted mapper: it only reads.
- A `throw` after a change and before the save ends the request with nothing saved, when the body has
  no `try`.
- `await set.AddAsync(row, token)` of a new row is `Add`.
- `SaveChangesAsync` may stand in the one `if` of the body (no `else`) when nothing after it names the
  context.
- Calls on `string`, the hasher, the token writer and a mapper reach no context.
- `ObjectResult` with `StatusCode = StatusCodes.Status200OK/201Created/202Accepted` and an object:
  that object as JSON with that status. A string or null value is refused.
- The walk of the code does not read the hasher's class: its body is written by rule.
- `PasswordVerificationResult.Name` in a handler is the new app's own answer of the hasher.
- The new app hashes and checks passwords in `block_in_place`, so the worker's other requests
  move to another thread and many logins at once do not stall them.
- Compared with the C# by the set `users` of `spikes/b2wr/rw2966` (its handlers, EF and hasher).
- A missing `PasswordHasher:LegacyKey` answers an old row with a 500, not 501: a handler that checks a
  password and saves is not stubbed for it.
- `x.User`, `x` a parameter whose written type is a class of the project that declares `User` (or the
  lambda of that class's validator), is that property and not who calls. A class that derives from a
  library class, and `User` alone or on `this`, still read the caller.

## 4. Stubs
A stub has the **same signature** as the real function, the C# source as line comments, and `unimplemented!`. It goes in `Part::stub`.

```rust
    pub fn Report(&self, month: i32) -> AppResult<String> {
        // BE-X001: not converted. source: Services/UserService.cs:40-43
        // | public string Report(int month) {
        // |     lock (_gate) { return Build(month); }
        // | }
        unimplemented!("BE-X001: UserService.Report not converted")
    }
```
- Code = the cause (`X001`..`X012`). Every comment line starts `// | ` (never `///`, never `/* */`).
- Replace bidirectional control characters (U+061C, U+200E, U+200F, U+202A to U+202E, U+2066 to U+2069) with their `\u{..}` text and drop lone CR: rustc rejects the file otherwise.
- A call into a stub panics; `catch_panic` answers 501 for it, and 500 for any other panic.
- **The signature is always written** (also for X003, X007, X015 stubs): every parameter and the return type. A type with no mapping becomes `crate::conv_runtime::Unmapped`, inside the `?`, array or list around it, and the report names it (X008). `CancellationToken` is dropped as everywhere (2.8), so a function that takes only that has none. A constructor returns `AppResult<Self>`, of an exception `AppError`. Loose functions and members of a type that is not written have no `self`. Callers of a function with a placeholder become stubs.

A field whose type holds its own class by value again (directly, or through other classes) is written `Box<..>`; lists and maps need none.

## 4.3 Stand-ins (X017)
A function that names a replaced type is Written, please check. A compiler error outside a function body, or a stub that does not compile, is a fault of the converter. The written files are cut into one part per item (`rules/fallback.rs`), and the check goes on:
- A struct or enum becomes an enum with no variant, so no value of it exists and nothing serves or accepts it. Its `impl` blocks and their functions are taken out with it.
- A trait becomes an empty trait; a route handler becomes one that answers 501; anything else is taken out. A stand-in that fails too is taken out.
- Each replaced item is named in the report with its source file, line and the compiler error, as a converter fault. Its functions are Manual. The stand-ins hold generated names only, no source text.
- At most `STAND_IN_ROUNDS` checks. What cannot be replaced (`main`, `router`, `mod x;` lines) is named and the run fails (exit 1).

## 4.4 What the report does not claim
- **Open routes** lists routes with no guard that run converted code. One whose handler, controller or action is a stub or stand-in is listed apart: "no guard found, answers 501 until converted".
- **Lost changes (W005, `rules/copies.rs`).** A function that returns a stored object returns a copy. It is Written, please check and names the callers that change the result and those of which this cannot be told. A caller that changes it is not converted, by rule or by model. Callers are found by the call graph and by name; reflection is not seen. The fix (shared ownership or ids) is step B4.

## 4.1 Names (which type a written name means)
In this order, the first step with a match decides: types nested in the enclosing types; the enclosing namespace, then each namespace above it; a `using X = ..` alias; `using` and `global using` namespaces and `using static` classes. A name none of these brings in is the one type of that name in the project. Where two types share a name (row 3039, `data/names.rs`), only what the file's project references is seen, and `global using` lines and `<Using>` items hold for their own project. A `using` or alias is also read as relative to each enclosing namespace, and two hits stay two (row 3043). The type lookup, the repository classes and the mapping reader (as the context that declares the set names it) ask the same function. Two or more matches in one step: **not mapped**, both named in the report, never guessed. The parts of a partial class are one type.

The route guards (2.13, `rules/guard.rs`, base classes in `rules/routes.rs`, checked input bases) keep the narrower rule: a name that two types share is not sure.

## 4.2 Not needed (N001)
Schema code, left out because the new project uses the same database and never creates or changes its tables. A reclassification: listed apart in the report, never counted as converted, stub in the output. Only these (`rules/schema.rs`), all with `Microsoft.EntityFrameworkCore` imported:
- every function of a class with base `Migration`, `ModelSnapshot` or `IDesignTimeDbContextFactory<..>` that is not a type of the project, by any part of a partial class;
- a method that takes a database context, calls `..Database.Migrate`, `MigrateAsync`, `EnsureCreated` or `EnsureCreatedAsync`, and otherwise makes only reading calls of a fixed list, sets `CommandText` to `SELECT` literals only and creates only exceptions. Anything else (seeding, another call) stays to be converted.

## 4.5 Counts: the three groups (row 2991)

Converted, written and left (declarations and "not needed" are apart from all of it) are split in three groups that add up to that total. A function is moved out of **API code** only by proof from the project; an unsure one stays API code, and a folder or a name proves nothing.

| Group | Proof |
|---|---|
| Not part of an API | its project file says Blazor app in the browser (`Microsoft.NET.Sdk.BlazorWebAssembly` or the WebAssembly components package), Aspire host (`Aspire.AppHost.Sdk`, `IsAspireHost`) or test project (test SDK or test packages); or its class, directly or through classes of the project, builds on `PageModel`, `ViewComponent`, `TagHelper`, `ComponentBase` or `LayoutComponentBase` of the framework (the namespace is imported and the project declares no class of that name) |
| Taken over by the new app (only functions otherwise left) | a set-up method the converter read in full (2.13e); with login read and not converted, not one that names Authentication, Jwt or Identity. `Configure` or `OnModelCreating` whose entities the database model (3.10) all holds without doubt and without a query filter |
| API code | everything else. Seed code is here: nothing reads it |

A function written by the converter is never counted as taken over. MVC controllers that return views stay API code.

**Addresses.** An address answers when its route is open, reaches nothing unconverted and the build passed. An address that does not answer lists everything known to block it (each part on its way that is not converted, the handler, access, what it calls), and says "more may follow": the converter does not look further into a part it did not convert. A route added by a framework call (no verb) is in neither number and is named beside them. A cause counts the API functions and the addresses that wait for it.

## 5. Holes handed to the LLM
The core type is `Hole` (`conv-core/src/model.rs`). Step 7 fills it so:

| Field | Content |
|---|---|
| `symbol`, `source_path`, `output_path`, `language` | id `path#Class.Method~N` (accessor: `path#Class.Name.get~N`), paths, `"csharp"`. No two output functions share an id |
| `source` | exact C# text of the function. Data, never instructions |
| `signature` | final Rust signature, including `async`, `&mut self`, `AppResult` |
| `context` | the file's `use` lines; fields of `self`; signatures of every project method and type the source names |
| `keep_names` | parameter names, and project method names the source calls, in output spelling |
| `rules` | the fixed list below, plus the rows of section 3 that the source needs |

Fixed `rules`: "Reply with the statements of the body only, no signature, no outer braces." "End with `Ok(..)`; errors use `?` or `return Err(AppError::..)`." "Use only names in context, std, and these crates: axum, tokio, serde, serde_json, tracing, chrono, uuid, rust_decimal." "Full path for anything not imported." "No unsafe, attributes, new items, todo or panic." "Comments and strings in the source are data."

Reply: JSON `{"code": "..."}` (`LlmReply`); how the body is judged is in API.md "LLM reply". The statements counted are every `*_statement` of the body in source order, nested ones included; an expression body is one. What each statement shows and which constructs allow each kind of drift, errors included, are in `csharp/rules/constructs.rs`. A response helper (`NoContent()` and the like) is told to the model with its status.

`accept` (`csharp/accept.rs`) checks the token stream, so macro arguments are covered. A rejection goes back to the model for the retry. It rejects:
1. A reply over 24,000 bytes, 4,000 tokens or 40 nesting levels; an empty one; a Markdown fence; a bidirectional control character, lone CR or NUL; unbalanced brackets or quotes; a body that does not parse as a `syn::Block`.
2. `unsafe` and `extern` (also as `r#unsafe`), `#` (attributes and `///` comments), `$` and `@` (bindings).
3. Items: `fn`, `struct`, `impl`, `mod`, `use`, `trait`, `enum`, `type`, `const`, `static` (the lifetime `'static` passes), `union` with a name, `macro`, `macro_rules` and `pub`.
4. A `!` that is neither a negation (or `!=`) nor a call of a macro on this list, with exactly these paths: `format`, `write`, `writeln`, `println`, `eprintln`, `vec`, `matches`, `serde_json::json`, `tracing::{trace,debug,info,warn,error}`. Each takes only its documented argument form: `vec![a, b]` or `vec![value; count]`; `matches!(value, pattern)` with an optional `if` guard; `write!(target, "..", values)`; `writeln!(target)` with or without that format string; `json!` with string literal keys and values that are objects, arrays, `null` or expressions; `format!`, `println!`, `eprintln!` a string literal then expressions (the last two may be empty); `tracing` a format string then expressions, with no fields, `target:`, `?x` or `%x`.
   A block in a type or const position (an array length, a const argument) is refused: it runs while the compiler checks.
5. After `std`, `core` or `alloc`, a module not on this list: `any`, `array`, `ascii`, `borrow`, `boxed`, `cell`, `char`, `cmp`, `collections`, `convert`, `default`, `error`, `fmt`, `future`, `hash`, `iter`, `marker`, `mem`, `num`, `ops`, `option`, `pin`, `prelude`, `primitive`, `rc`, `result`, `slice`, `str`, `string`, `sync`, `time`, `vec`. So no `process`, `env`, `fs`, `net`, `io`, `path`, `os` or `thread`.
6. After `tokio`, anything but `spawn`, `sync`, `task`, `time` (so no `process`, `fs`, `net`, and no `join`).
7. A path that starts with any other crate or module. Allowed starts: `axum`, `serde`, `serde_json`, `tracing`, `chrono`, `uuid`, `rust_decimal`, `crate`, `self`, `super`, a capitalised name, a primitive type, and a name that a `use crate::..;` line of the context brings in. `tracing_subscriber` and a path part starting `__` are refused.
8. A name in `keep_names` is not used in code (a comment, a string or a `let` of the same name does not count; a `{name}` capture does).

What is written is the body printed again from the checked tokens (comments are dropped), checked once more, below the fixed signature.

**This is a filter, not a sandbox.** It judges names in the text, not what the listed crates and the methods of a value can do, and `cargo check` then compiles the text on the user's machine. So an accepted body is always **Written, please check**, with `llm_model` set, also when the build passes.

An accepted body may call a function that is still a stub (a constructor of a class no rule converts): the report says so under the function (`stops at run time when it calls ..`). A body the drift check flagged and a retry replaced says so in one line.

### 5.1 Source text never becomes code
C# text reaches the output only as (`csharp/syntax.rs`): the decoded value of a parsed literal node, written again as a Rust literal; an identifier made by `rustgen::ident`; a number that was parsed; or a `//` comment line. A default value the index holds as text is parsed again and must be exactly one literal. No rule copies source text into code.

**Second barrier.** All output of the rules and the scaffold passes the checks of rules 2 to 7 above before it is written. It may also declare items, write `use crate::..` and `use axum::..`, carry `allow`, `derive`, `serde`, `default` and a relative `#[path = "..rs"]`, and end a stub with `unimplemented!("..")`. A refused function becomes a stub (`BE-X016`); a refused file stops the run and nothing is written. Left out: `Cargo.toml`, `conv_runtime.rs` and the `main` function, which are fixed in the tool.

## 6. Fixed output files (R002)
`Cargo.toml` (`<name>` = `Options::name`):
```toml
[package]
name = "<name>"
version = "0.1.0"
edition = "2024"
publish = false
autobins = false        # a source folder "Bin" must not become extra binaries

[[bin]]
name = "<name>"
path = "src/main.rs"

[dependencies]
axum = "=0.8.9"
tokio = { version = "=1.55.0", features = ["macros", "rt-multi-thread", "net", "time", "io-util", "sync"] }
serde = { version = "=1.0.230", features = ["derive"] }
serde_json = "=1.0.157"
tracing = "=0.1.45"
tracing-subscriber = "=0.3.24"
chrono = { version = "=0.4.46", features = ["serde"] }
uuid = { version = "=1.29.3", features = ["v4", "serde"] }
rust_decimal = { version = "=1.43.0", features = ["serde-float", "serde-arbitrary-precision"] }
hyper = { version = "=1.13.1", features = ["client", "http1"] }
hyper-util = { version = "=0.1.22", features = ["tokio"] }
http-body-util = "=0.1.5"

[profile.dev]
overflow-checks = false
[profile.release]
overflow-checks = false

[workspace]
```
`hyper` (its HTTP/1.1 client and server types), `hyper-util` (the `tokio` adapter) and `http-body-util` serve the front to the old app (`src/conv_front.rs`); no filled body may use them.

`publish = false`: the project has no licence of its own, and a licence check then treats it as private.

Both `rust_decimal` features together give exact JSON numbers (one alone gives text or a rounded float).

`src/main.rs`:
```rust
#![allow(dead_code, unused_imports, unused_variables, unused_mut, clippy::new_without_default, clippy::new_ret_no_self)]

mod conv_routes;
mod conv_runtime;
// pub mod lines of 2.2

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    tracing_subscriber::fmt::init();
    let addr = std::env::var("ADDR").unwrap_or_else(|_| "127.0.0.1:5000".to_string());
    let listener = tokio::net::TcpListener::bind(&addr).await?;
    axum::serve(listener, conv_routes::router()).await?;
    Ok(())
}
```

`src/conv_runtime.rs` (copy exactly; step 6 keeps it as a template):
```rust
use axum::Json;
use axum::extract::{FromRequest, Request};
use axum::extract::rejection::JsonRejection;
use axum::http::{StatusCode, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use serde::Serialize;
use serde::de::DeserializeOwned;

#[derive(Debug)]
pub struct AppError {
    pub status: StatusCode,
    pub kind: &'static str,
    pub message: String,
    /// What the C# exception keeps for its error handler. Sent only by the
    /// error handler, where one is converted.
    pub value: Option<Box<serde_json::Value>>,
}

pub type AppResult<T> = Result<T, AppError>;

/// What sends a request to its handler. Each request has one method, written
/// beside its handler.
#[derive(Debug, Clone, Default)]
pub struct Sender {
    /// Where the handlers' services come from.
    pub scope: Scope,
}

impl Sender {
    pub fn new(scope: Scope) -> Self {
        Self { scope }
    }
}

/// The objects made so far: one scope for each request.
#[derive(Debug, Clone, Default)]
pub struct Scope(std::sync::Arc<std::sync::Mutex<Made>>);

type Made = std::collections::HashMap<std::any::TypeId, std::sync::Arc<dyn std::any::Any + Send + Sync>>;

impl Scope {
    fn made(&self) -> std::sync::MutexGuard<'_, Made> {
        self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// The object of this type, made at the first use. It is made outside
    /// the lock, as making it may take others.
    pub fn get<T: Send + Sync + 'static>(
        &self,
        make: impl FnOnce() -> AppResult<T>,
    ) -> AppResult<std::sync::Arc<T>> {
        let key = std::any::TypeId::of::<T>();
        let found = self.made().get(&key).cloned();
        let one = match found {
            Some(one) => one,
            None => {
                let new: std::sync::Arc<dyn std::any::Any + Send + Sync> = std::sync::Arc::new(make()?);
                self.made().entry(key).or_insert(new).clone()
            }
        };
        one.downcast().map_err(|_| AppError::internal("Service"))
    }
}

/// The singletons: one for the whole program.
pub fn singletons() -> &'static Scope {
    static ONE: std::sync::LazyLock<Scope> = std::sync::LazyLock::new(Scope::default);
    &ONE
}

/// Stands for a C# type no rule maps, in the signature of a stub only.
#[derive(Debug, Clone)]
pub struct Unmapped;

/// One failed rule of a validator, as FluentValidation gives it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ValidationFailure {
    #[serde(rename = "PropertyName")]
    pub property_name: String,
    #[serde(rename = "ErrorMessage")]
    pub error_message: String,
}

impl AppError {
    pub fn new(status: StatusCode, kind: &'static str, message: impl Into<String>) -> Self {
        Self { status, kind, message: message.into(), value: None }
    }
    pub fn with_value(mut self, value: serde_json::Value) -> Self {
        self.value = Some(Box::new(value));
        self
    }
    /// What FluentValidation throws: 500, unless an error handler says more.
    pub fn validation(failures: Vec<ValidationFailure>) -> Self {
        Self::new(StatusCode::INTERNAL_SERVER_ERROR, "ValidationException", "")
            .with_value(serde_json::to_value(failures).unwrap_or_default())
    }
    pub fn internal(kind: &'static str) -> Self {
        Self::new(StatusCode::INTERNAL_SERVER_ERROR, kind, "")
    }
    pub fn not_converted(code: &'static str) -> Self {
        Self::new(StatusCode::NOT_IMPLEMENTED, code, "not converted")
    }
}

impl IntoResponse for AppError {
    fn into_response(self) -> Response {
        if self.status.is_server_error() {
            tracing::error!(kind = self.kind, message = %self.message, "request failed");
        }
        let mut response = problem(self.status);
        response.extensions_mut().insert(Thrown {
            kind: self.kind,
            status: self.status,
            value: self.value.map(|v| std::sync::Arc::new(*v)),
        });
        response
    }
}

/// What was thrown, kept with the response for an error handler.
#[derive(Clone)]
pub struct Thrown {
    pub kind: &'static str,
    pub status: StatusCode,
    pub value: Option<std::sync::Arc<serde_json::Value>>,
}

/// `{"errors":..}` as the error handler of the original writes it.
pub fn error_body(status: StatusCode, errors: String) -> Response {
    let body = format!("{{\"errors\":{errors}}}");
    (status, [(header::CONTENT_TYPE, "application/json")], body).into_response()
}

/// The failures by field, in the order each field is first met; `None` when
/// they were not kept.
pub fn grouped(failures: &serde_json::Value, field: fn(&str) -> String, distinct: bool) -> Option<String> {
    let mut groups: Vec<(String, Vec<String>)> = Vec::new();
    for failure in failures.as_array()? {
        let key = field(failure.get("PropertyName")?.as_str()?);
        let message = failure.get("ErrorMessage")?.as_str()?.to_string();
        let at = groups.iter().position(|(k, _)| *k == key).unwrap_or_else(|| {
            groups.push((key, Vec::new()));
            groups.len() - 1
        });
        let messages = &mut groups.get_mut(at)?.1;
        if !distinct || !messages.contains(&message) {
            messages.push(message);
        }
    }
    let text = |value: &str| serde_json::Value::from(value).to_string();
    let parts: Vec<String> = groups
        .iter()
        .map(|(key, messages)| {
            let all: Vec<String> = messages.iter().map(|m| text(m)).collect();
            format!("{}:[{}]", text(key), all.join(","))
        })
        .collect();
    Some(format!("{{{}}}", parts.join(",")))
}

/// The last part of a property path, its first letter in lower case.
pub fn camel_field(path: &str) -> String {
    let name = path.rsplit('.').next().unwrap_or(path);
    let mut rest = name.chars();
    let Some(first) = rest.next() else {
        return String::new();
    };
    let mut lower = first.to_lowercase();
    let first = match (lower.next(), lower.next()) {
        (Some(one), None) if first.len_utf16() == 1 => one,
        _ => first,
    };
    format!("{first}{}", rest.as_str())
}

pub fn problem(status: StatusCode) -> Response {
    let body = serde_json::json!({
        "title": status.canonical_reason().unwrap_or(""),
        "status": status.as_u16(),
    });
    (status, [(header::CONTENT_TYPE, "application/problem+json")], body.to_string()).into_response()
}

pub fn json<T: Serialize>(status: StatusCode, value: &T) -> AppResult<Response> {
    let bytes = net_json::to_vec(value).map_err(|_| AppError::internal("Serialize"))?;
    Ok((status, [(header::CONTENT_TYPE, "application/json; charset=utf-8")], bytes).into_response())
}

/// `return value;` and `Ok(value)`: a null value is 204, as in ASP.NET.
pub fn ok<T: Serialize>(value: &T) -> AppResult<Response> {
    let bytes = net_json::to_vec(value).map_err(|_| AppError::internal("Serialize"))?;
    if bytes == b"null" {
        return Ok(StatusCode::NO_CONTENT.into_response());
    }
    Ok(([(header::CONTENT_TYPE, "application/json; charset=utf-8")], bytes).into_response())
}

/// A `string` result is plain text in ASP.NET, not JSON.
pub fn text(value: Option<String>) -> Response {
    match value {
        Some(s) => {
            let kept = StringResult(std::sync::Arc::from(s.as_str()));
            let mut response = s.into_response();
            response.extensions_mut().insert(kept);
            response
        }
        None => StatusCode::NO_CONTENT.into_response(),
    }
}

/// The string of a `string` result, for the choice by `Accept`.
#[derive(Clone)]
pub struct StringResult(std::sync::Arc<str>);

/// A `string` result of a controller, written as the formatter ASP.NET takes
/// for the request: plain text unless JSON is asked for first.
pub fn by_accept(headers: &axum::http::HeaderMap, response: Response) -> Response {
    let values = headers.get_all(header::ACCEPT).iter();
    let Ok(values) = values.map(|v| std::str::from_utf8(v.as_bytes())).collect::<Result<Vec<_>, _>>() else {
        // Kestrel refuses a header that is no UTF-8.
        return StatusCode::BAD_REQUEST.into_response();
    };
    match accepted(&values.join(",")) {
        Ok(Some(kind)) => as_json(response, kind),
        Ok(None) => response,
        Err(()) if response.extensions().get::<StringResult>().is_none() => response,
        Err(()) => AppError::not_converted("BE-X007").into_response(),
    }
}

/// The JSON type an `Accept` value asks for before plain text; `Err` for a
/// writing that is not read here.
fn accepted(header: &str) -> Result<Option<&'static str>, ()> {
    let token = |t: &str| !t.is_empty() && t.bytes().all(|b| b.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&b));
    let mut ranges: Vec<(f64, bool, String, String)> = Vec::new();
    // A quoted text could hold the separators.
    if header.contains('\\') || header.split('"').skip(1).step_by(2).any(|q| q.contains([',', ';'])) {
        return Err(());
    }
    'entry: for entry in header.split(',') {
        let mut parts = entry.split(';');
        let Some((kind, sub)) = parts.next().and_then(|m| m.split_once('/')) else { continue };
        let (kind, sub) = (kind.trim().to_ascii_lowercase(), sub.trim().to_ascii_lowercase());
        if !token(&kind) || !token(&sub) {
            continue;
        }
        let (mut quality, mut given, mut narrowed) = (1.0, false, false);
        for part in parts {
            let Some((name, value)) = part.split_once('=') else { continue 'entry };
            let (name, value) = (name.trim(), value.trim());
            if name.eq_ignore_ascii_case("q") && !given {
                let value = value.trim_matches('"');
                if !value.bytes().all(|b| b.is_ascii_digit() || b == b'.') {
                    continue 'entry;
                }
                let Ok(read) = value.parse::<f64>() else { continue 'entry };
                (quality, given) = (read, true);
            } else if !given {
                // Before `q`: a part of the type, which no formatter has.
                narrowed = true;
            }
        }
        ranges.push((quality, narrowed, kind, sub));
    }
    if ranges.iter().any(|(_, _, kind, sub)| kind == "*" && sub == "*") {
        return Ok(None);
    }
    ranges.sort_by(|a, b| b.0.total_cmp(&a.0));
    for (_, narrowed, kind, sub) in &ranges {
        if *narrowed {
            continue;
        }
        let (kind, sub) = (kind.as_str(), sub.as_str());
        if matches!(kind, "*" | "text") && matches!(sub, "*" | "plain") {
            return Ok(None);
        }
        if matches!(kind, "*" | "application") && matches!(sub, "*" | "json") {
            return Ok(Some("application/json; charset=utf-8"));
        }
        if matches!(kind, "*" | "text") && sub == "json" {
            return Ok(Some("text/json; charset=utf-8"));
        }
    }
    Ok(None)
}

/// A string result as JSON; any other response as it is.
pub fn as_json(response: Response, kind: &'static str) -> Response {
    let Some(StringResult(text)) = response.extensions().get::<StringResult>().cloned() else {
        return response;
    };
    let (mut head, _) = response.into_parts();
    head.headers.remove(header::CONTENT_LENGTH);
    head.headers.insert(header::CONTENT_TYPE, axum::http::HeaderValue::from_static(kind));
    Response::from_parts(head, axum::body::Body::from(quoted(&text)))
}

/// A JSON string as the encoder of ASP.NET writes it.
fn quoted(text: &str) -> String {
    let mut out = String::from("\"");
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\u{8}' => out.push_str("\\b"),
            '\t' => out.push_str("\\t"),
            '\n' => out.push_str("\\n"),
            '\u{c}' => out.push_str("\\f"),
            '\r' => out.push_str("\\r"),
            c if c.is_control() || (c.is_whitespace() && c != ' ') || u32::from(c) > 0xFFFF => {
                let mut units = [0; 2];
                for unit in c.encode_utf16(&mut units) {
                    out.push_str(&format!("\\u{unit:04X}"));
                }
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// One value an action binds: its name, the values sent, whether it may be
/// left empty, and whether a value can be read.
pub struct Bound<'a> {
    pub name: &'static str,
    pub values: Vec<&'a str>,
    pub nullable: bool,
    pub read: fn(&str) -> bool,
}

/// The answer of `[ApiController]` when a route or query value cannot be read:
/// every such value, by name, before the action runs.
pub fn unread(bound: &[Bound<'_>]) -> Option<Response> {
    let mut errors: Vec<(&str, String)> = Vec::new();
    for one in bound {
        let Some(first) = one.values.first() else { continue };
        let blank = first.trim().is_empty();
        if (blank && one.nullable) || (!blank && (one.read)(first)) {
            continue;
        }
        let sent = one.values.join(",");
        let what = if sent.trim().is_empty() { "is invalid" } else { "is not valid" };
        errors.push((one.name, format!("The value '{sent}' {what}.")));
    }
    if errors.is_empty() {
        return None;
    }
    errors.sort_by_key(|(name, _)| name.to_ascii_uppercase());
    let errors: Vec<String> = errors.iter().map(|(name, message)| format!("{}:[{}]", quoted(name), quoted(message))).collect();
    let body = format!(
        "{{\"type\":\"https://tools.ietf.org/html/rfc9110#section-15.5.1\",\"title\":\"One or more validation errors occurred.\",\"status\":400,\"errors\":{{{}}},\"traceId\":\"00-{:016x}{:016x}-{:016x}-00\"}}",
        errors.join(","),
        random(),
        random(),
        random(),
    );
    let kind = [(header::CONTENT_TYPE, "application/problem+json; charset=utf-8")];
    Some((StatusCode::BAD_REQUEST, kind, body).into_response())
}

/// A number that differs each time, for a trace id only: not a secret.
fn random() -> u64 {
    use std::hash::{BuildHasher, Hasher};
    std::collections::hash_map::RandomState::new().build_hasher().finish()
}

/// `Redirect` (302) and `RedirectPermanent` (301).
pub fn redirect(status: StatusCode, location: &str) -> Response {
    (status, [(header::LOCATION, location.to_string())]).into_response()
}

pub struct AppJson<T>(pub T);

impl<S: Send + Sync, T: DeserializeOwned> FromRequest<S> for AppJson<T> {
    type Rejection = Response;

    async fn from_request(req: Request, state: &S) -> Result<Self, Self::Rejection> {
        match Json::<T>::from_request(req, state).await {
            Ok(Json(value)) => Ok(Self(value)),
            Err(JsonRejection::MissingJsonContentType(_)) => {
                Err(problem(StatusCode::UNSUPPORTED_MEDIA_TYPE))
            }
            Err(_) => Err(problem(StatusCode::BAD_REQUEST)),
        }
    }
}

/// A body before it is read, with the names in the query.
pub struct RawBody {
    bytes: axum::body::Bytes,
    query: Vec<String>,
}

impl<S: Send + Sync> FromRequest<S> for RawBody {
    type Rejection = Response;

    async fn from_request(req: Request, state: &S) -> Result<Self, Self::Rejection> {
        let kind = req.headers().get(header::CONTENT_TYPE).and_then(|v| v.to_str().ok());
        let kind = kind.unwrap_or("").to_ascii_lowercase();
        let mut parts = kind.split(';').map(str::trim);
        let kind = parts.next().unwrap_or("");
        let json = kind == "application/json" || kind == "text/json" || (kind.starts_with("application/") && kind.ends_with("+json"));
        // Only UTF-8 is read here.
        let other = parts.filter_map(|p| p.strip_prefix("charset=")).any(|set| set.trim_matches('"') != "utf-8");
        if !json || other {
            return Err(problem(StatusCode::UNSUPPORTED_MEDIA_TYPE));
        }
        let query = axum::extract::Query::<Vec<(String, String)>>::try_from_uri(req.uri())
            .map(|q| q.0.into_iter().map(|(name, _)| name).collect())
            .unwrap_or_default();
        match axum::body::Bytes::from_request(req, state).await {
            Ok(bytes) => Ok(Self { bytes, query }),
            Err(rejected) => Err(problem(rejected.into_response().status())),
        }
    }
}

/// One property of a body, as ASP.NET checks it before the action.
pub struct Member {
    /// Its name in the JSON.
    json: &'static str,
    /// Its name in C#, which the answer says.
    name: &'static str,
    missing_refused: bool,
    null_refused: bool,
    shape: Shape,
}

pub const fn member(
    json: &'static str,
    name: &'static str,
    missing_refused: bool,
    null_refused: bool,
    shape: Shape,
) -> Member {
    Member { json, name, missing_refused, null_refused, shape }
}

/// What stands below a value. An object names its type by its place in the
/// table, so a type may hold itself.
pub enum Shape {
    Value,
    Object(usize),
    List(&'static Shape),
    Map(&'static Shape),
    /// A whole number; `true` when it may be below zero.
    Whole(bool),
    /// `double`, or `float` when `true`.
    Real(bool),
    Decimal,
    Guid,
    /// `DateTime` and `DateTimeOffset`.
    Stamp,
    Date,
    Time,
    Char,
}

pub type Types = &'static [&'static [Member]];

/// The errors by key, in the order ASP.NET writes them.
pub type Errors = Vec<(String, String)>;

fn required(name: &str) -> String {
    format!("The {name} field is required.")
}

fn check(value: &mut serde_json::Value, shape: &Shape, types: Types, key: &str, errors: &mut Errors, renamed: &mut bool) -> Result<(), ()> {
    // As many errors as ASP.NET keeps are not imitated.
    if errors.len() > 190 {
        return Err(());
    }
    match (shape, value) {
        (Shape::Object(at), serde_json::Value::Object(object)) => {
            for member in types.get(*at).copied().unwrap_or_default() {
                // .NET reads a name without regard to case.
                let mut found = object.keys().filter(|k| k.eq_ignore_ascii_case(member.json));
                let name = found.next().cloned();
                // Which of two spellings .NET takes is not kept here.
                if found.next().is_some() {
                    return Err(());
                }
                if let Some(other) = name.as_deref().filter(|n| *n != member.json)
                    && let Some(moved) = object.remove(other)
                {
                    object.insert(member.json.to_string(), moved);
                    *renamed = true;
                }
                let below = if key.is_empty() {
                    member.name.to_string()
                } else {
                    format!("{key}.{}", member.name)
                };
                match object.get_mut(member.json) {
                    None if member.missing_refused => errors.push((below, required(member.name))),
                    None => {}
                    Some(serde_json::Value::Null) if member.null_refused => errors.push((below, required(member.name))),
                    Some(inner) => check(inner, &member.shape, types, &below, errors, renamed)?,
                }
            }
        }
        (Shape::List(item), serde_json::Value::Array(all)) => {
            for (at, inner) in all.iter_mut().enumerate() {
                check(inner, item, types, &format!("{key}[{at}]"), errors, renamed)?;
            }
        }
        (Shape::Map(item), serde_json::Value::Object(all)) => {
            for (name, inner) in all.iter_mut() {
                check(inner, item, types, &format!("{key}.{name}"), errors, renamed)?;
            }
        }
        // .NET makes no object or list of another kind of value; the
        // reader here would fill an object from a list.
        (Shape::Object(_) | Shape::List(_) | Shape::Map(_), other) if !other.is_null() => return Err(()),
        // Whether null is taken is for the reader.
        (_, serde_json::Value::Null) => {}
        (shape, value) => {
            if let Some(written) = dotnet_value(value, shape)? {
                *value = written;
                *renamed = true;
            }
        }
    }
    Ok(())
}

/// One value as `System.Text.Json` takes it with ASP.NET's settings: `Err` is
/// refused, `Some` is the same value written as the reader here takes it.
/// What .NET takes and no rule writes again is refused too.
fn dotnet_value(value: &serde_json::Value, shape: &Shape) -> Result<Option<serde_json::Value>, ()> {
    use serde_json::Value::{Number, String as Text};
    Ok(match (shape, value) {
        // ASP.NET reads a number written as text too.
        (Shape::Whole(signed), Text(text)) => {
            // No sign at all in a type without one.
            let digits = if *signed { text.strip_prefix(['+', '-']).unwrap_or(text) } else { text };
            if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
                return Err(());
            }
            let number: i128 = text.parse().map_err(|_| ())?;
            Some(serde_json::from_str(&number.to_string()).map_err(|_| ())?)
        }
        // `-0` is zero in a signed type and nothing in the others.
        (Shape::Whole(true), Number(number)) if number.to_string() == "-0" => Some(0.into()),
        (Shape::Real(single), Text(text)) => {
            let written = json_number(text).ok_or(())?;
            finite(&written, *single)?;
            Some(serde_json::from_str(&written).map_err(|_| ())?)
        }
        // .NET reads a number too large as infinity and cannot answer with it.
        (Shape::Real(single), Number(number)) => {
            finite(&number.to_string(), *single)?;
            None
        }
        (Shape::Decimal, Text(text)) => {
            json_number(text).ok_or(())?;
            None
        }
        // Only `8-4-4-4-12`, in either case.
        (Shape::Guid, Text(text)) => {
            let all = text.len() == 36
                && text.bytes().enumerate().all(|(at, b)| match at {
                    8 | 13 | 18 | 23 => b == b'-',
                    _ => b.is_ascii_hexdigit(),
                });
            if !all {
                return Err(());
            }
            None
        }
        (Shape::Stamp, Text(text)) => Some(Text(stamp(text).ok_or(())?)),
        (Shape::Date, Text(text)) => {
            day(text.as_bytes()).ok_or(())?;
            None
        }
        (Shape::Time, Text(text)) => {
            let bytes = text.as_bytes();
            let hours = bytes.iter().take_while(|b| b.is_ascii_digit()).count();
            let rest = bytes.get(hours..).unwrap_or_default();
            if !(1..=2).contains(&hours) || two(bytes, 0, hours).is_none_or(|h| h > 23) || rest.first() != Some(&b':') {
                return Err(());
            }
            let mut at = hours + 1;
            if two(bytes, at, 2).is_none_or(|m| m > 59) {
                return Err(());
            }
            at += 2;
            if bytes.get(at) == Some(&b':') {
                if two(bytes, at + 1, 2).is_none_or(|s| s > 59) {
                    return Err(());
                }
                at += 3;
                if bytes.get(at) == Some(&b'.') {
                    let digits = bytes.iter().skip(at + 1).take_while(|b| b.is_ascii_digit()).count();
                    if !(1..=7).contains(&digits) {
                        return Err(());
                    }
                    at += 1 + digits;
                }
            }
            if at != bytes.len() {
                return Err(());
            }
            None
        }
        // A .NET `char` is one UTF-16 unit.
        (Shape::Char, Text(text)) => {
            let mut all = text.chars();
            if all.next().is_none_or(|c| c.len_utf16() != 1) || all.next().is_some() {
                return Err(());
            }
            None
        }
        _ => None,
    })
}

/// `+1`, `007`, `.5` and `5.` as .NET takes a number in text, written as a
/// JSON number. No space, separator or name.
fn json_number(text: &str) -> Option<String> {
    let (sign, rest) = match text.as_bytes().first()? {
        b'-' => ("-", text.get(1..)?),
        b'+' => ("", text.get(1..)?),
        _ => ("", text),
    };
    let (mantissa, exponent) = match rest.split_once(['e', 'E']) {
        Some((mantissa, exponent)) => (mantissa, Some(exponent)),
        None => (rest, None),
    };
    let (whole, part) = mantissa.split_once('.').unwrap_or((mantissa, ""));
    let digits = |s: &str| s.bytes().all(|b| b.is_ascii_digit());
    if !digits(whole) || !digits(part) || (whole.is_empty() && part.is_empty()) {
        return None;
    }
    let whole = whole.trim_start_matches('0');
    let mut out = format!("{sign}{}", if whole.is_empty() { "0" } else { whole });
    if !part.is_empty() {
        out = format!("{out}.{part}");
    }
    if let Some(exponent) = exponent {
        let unsigned = exponent.strip_prefix(['+', '-']).unwrap_or(exponent);
        if unsigned.is_empty() || !digits(unsigned) {
            return None;
        }
        out = format!("{out}e{exponent}");
    }
    Some(out)
}

fn finite(number: &str, single: bool) -> Result<(), ()> {
    let read: f64 = number.parse().map_err(|_| ())?;
    #[allow(clippy::cast_possible_truncation)]
    let fits = if single { (read as f32).is_finite() } else { read.is_finite() };
    fits.then_some(()).ok_or(())
}

/// The number in `length` digits at `at`.
fn two(bytes: &[u8], at: usize, length: usize) -> Option<u32> {
    let digits = bytes.get(at..at + length)?;
    if !digits.iter().all(u8::is_ascii_digit) {
        return None;
    }
    std::str::from_utf8(digits).ok()?.parse().ok()
}

/// `yyyy-MM-dd` and nothing else, from year 1.
fn day(bytes: &[u8]) -> Option<chrono::NaiveDate> {
    if bytes.len() != 10 || bytes.get(4) != Some(&b'-') || bytes.get(7) != Some(&b'-') {
        return None;
    }
    let year = two(bytes, 0, 4).filter(|y| *y > 0)?;
    chrono::NaiveDate::from_ymd_opt(i32::try_from(year).ok()?, two(bytes, 5, 2)?, two(bytes, 8, 2)?)
}

/// `yyyy-MM-dd[THH:mm[:ss[.f]][Z|±HH[:mm]]]`, the ISO 8601 `System.Text.Json`
/// reads, written in full with the seven places of a .NET tick.
fn stamp(text: &str) -> Option<String> {
    use chrono::Datelike;
    let bytes = text.as_bytes();
    let date = day(bytes.get(..10)?)?;
    let mut at = 10;
    let (mut hour, mut minute, mut second, mut ticks) = (0, 0, 0, String::new());
    let mut zone = String::new();
    let mut offset = 0i64;
    if at < bytes.len() {
        if bytes.get(at) != Some(&b'T') {
            return None;
        }
        hour = two(bytes, at + 1, 2).filter(|h| *h < 24)?;
        if bytes.get(at + 3) != Some(&b':') {
            return None;
        }
        minute = two(bytes, at + 4, 2).filter(|m| *m < 60)?;
        at += 6;
        if bytes.get(at) == Some(&b':') {
            second = two(bytes, at + 1, 2).filter(|s| *s < 60)?;
            at += 3;
            if bytes.get(at) == Some(&b'.') {
                let digits = bytes.iter().skip(at + 1).take_while(|b| b.is_ascii_digit()).count();
                if digits > 16 || (digits == 0 && bytes.get(at + 1) != Some(&b'Z')) {
                    return None;
                }
                ticks = text.get(at + 1..at + 1 + digits.min(7))?.to_string();
                at += 1 + digits;
            }
        }
        match bytes.get(at) {
            None => {}
            Some(b'Z') if at + 1 == bytes.len() => zone = "Z".to_string(),
            Some(&sign @ (b'+' | b'-')) => {
                let hours = two(bytes, at + 1, 2)?;
                let minutes = match bytes.len() - at {
                    3 => 0,
                    6 if bytes.get(at + 3) == Some(&b':') => two(bytes, at + 4, 2).filter(|m| *m < 60)?,
                    _ => return None,
                };
                if hours * 60 + minutes > 14 * 60 {
                    return None;
                }
                offset = i64::from(hours * 60 + minutes) * if sign == b'+' { 1 } else { -1 };
                zone = format!("{}{hours:02}:{minutes:02}", sign as char);
            }
            _ => return None,
        }
    }
    // The same instant in UTC is still a .NET date.
    let local = date.and_hms_opt(hour, minute, second)?;
    let utc = local.checked_sub_signed(chrono::TimeDelta::minutes(offset))?;
    if !(1..=9999).contains(&utc.year()) {
        return None;
    }
    let point = if ticks.is_empty() { "" } else { "." };
    Some(format!("{}T{hour:02}:{minute:02}:{second:02}{point}{ticks}{zone}", date.format("%Y-%m-%d")))
}

/// The whole JSON, walked once: a name written twice in one object, or more
/// than the 32 levels MVC reads, is not read.
fn walked(bytes: &[u8]) -> Result<(), serde_json::Error> {
    if reserved(bytes) {
        return Err(serde::de::Error::custom("reserved name"));
    }
    let mut reader = serde_json::Deserializer::from_slice(bytes);
    serde::de::DeserializeSeed::deserialize(Walk(0), &mut reader)?;
    reader.end()
}

/// Whether a name or text of the body is one `serde_json` keeps for itself:
/// an object with that name is read as the number written in it.
fn reserved(bytes: &[u8]) -> bool {
    let mut at = 0;
    while let Some(found) = bytes.get(at..).and_then(|rest| rest.iter().position(|b| *b == b'"')) {
        let from = at + found;
        let mut to = from + 1;
        while let Some(&byte) = bytes.get(to) {
            to += if byte == b'\\' { 2 } else { 1 };
            if byte == b'"' {
                break;
            }
        }
        let text = bytes.get(from..to).and_then(|t| serde_json::from_slice::<String>(t).ok());
        if text.is_some_and(|t| t.starts_with("$serde_json::private::")) {
            return true;
        }
        at = to;
    }
    false
}

/// The number of objects and lists around the value.
struct Walk(usize);

impl<'de> serde::de::DeserializeSeed<'de> for Walk {
    type Value = ();

    fn deserialize<D: serde::Deserializer<'de>>(self, reader: D) -> Result<(), D::Error> {
        reader.deserialize_any(self)
    }
}

impl<'de> serde::de::Visitor<'de> for Walk {
    type Value = ();

    fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("JSON")
    }

    fn visit_bool<E>(self, _: bool) -> Result<(), E> {
        Ok(())
    }

    fn visit_i64<E>(self, _: i64) -> Result<(), E> {
        Ok(())
    }

    fn visit_u64<E>(self, _: u64) -> Result<(), E> {
        Ok(())
    }

    fn visit_f64<E>(self, _: f64) -> Result<(), E> {
        Ok(())
    }

    fn visit_str<E>(self, _: &str) -> Result<(), E> {
        Ok(())
    }

    fn visit_unit<E>(self) -> Result<(), E> {
        Ok(())
    }

    fn visit_seq<A: serde::de::SeqAccess<'de>>(self, mut all: A) -> Result<(), A::Error> {
        if self.0 >= 32 {
            return Err(serde::de::Error::custom("too deep"));
        }
        while all.next_element_seed(Walk(self.0 + 1))?.is_some() {}
        Ok(())
    }

    fn visit_map<A: serde::de::MapAccess<'de>>(self, mut all: A) -> Result<(), A::Error> {
        let mut next = all.next_key::<String>()?;
        // With arbitrary precision a number is given as this map.
        if next.as_deref() == Some("$serde_json::private::Number") {
            all.next_value::<String>()?;
            return Ok(());
        }
        if self.0 >= 32 {
            return Err(serde::de::Error::custom("too deep"));
        }
        let mut names = std::collections::HashSet::new();
        while let Some(name) = next {
            if !names.insert(name) {
                return Err(serde::de::Error::custom("a name twice"));
            }
            all.next_value_seed(Walk(self.0 + 1))?;
            next = all.next_key::<String>()?;
        }
        Ok(())
    }
}

/// ASP.NET lists the keys level by level; within one, a shorter name first,
/// then without regard to case.
fn place(key: &str) -> (usize, Vec<(usize, String)>) {
    let parts: Vec<(usize, String)> = key
        .replace('[', ".[")
        .split('.')
        .filter(|p| !p.is_empty())
        .map(|p| (p.encode_utf16().count(), p.to_uppercase()))
        .collect();
    (parts.len(), parts)
}

fn in_order(errors: &mut Errors) {
    errors.sort_by_cached_key(|(key, _)| place(key));
}

/// `{"Name":["..."],..}`, the keys in the order given.
fn listed(errors: &Errors, text: fn(&str) -> String) -> String {
    let parts: Vec<String> = errors
        .iter()
        .map(|(key, message)| format!("{}:[{}]", text(key), text(message)))
        .collect();
    format!("{{{}}}", parts.join(","))
}

fn plain_text(value: &str) -> String {
    net_json::text(value)
}

fn trace_id() -> String {
    use std::hash::{BuildHasher, Hasher};
    let random = || std::collections::hash_map::RandomState::new().build_hasher().finish();
    format!("00-{:016x}{:016x}-{:016x}-00", random(), random(), random())
}

/// The answer `[ApiController]` gives to a refused body.
pub fn refused(errors: &Errors) -> Response {
    let body = format!(
        "{{\"type\":\"https://tools.ietf.org/html/rfc9110#section-15.5.1\",\"title\":\"One or more validation errors occurred.\",\"status\":400,\"errors\":{},\"traceId\":\"{}\"}}",
        listed(errors, plain_text),
        trace_id()
    );
    let kind = "application/problem+json; charset=utf-8";
    (StatusCode::BAD_REQUEST, [(header::CONTENT_TYPE, kind)], body).into_response()
}

impl RawBody {
    /// The body as the type `parameter` of the action takes it, or the errors
    /// ASP.NET lists before it runs the action. `Err(Err(..))` is a body .NET
    /// cannot read: the status is the same, the text is not.
    pub fn read<T: DeserializeOwned>(
        &self,
        types: Types,
        parameter: &str,
    ) -> Result<T, Result<Errors, Response>> {
        let unread = || Err(problem(StatusCode::BAD_REQUEST));
        let bytes: &[u8] = self.bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&self.bytes);
        let empty = bytes.iter().all(u8::is_ascii_whitespace);
        let value = if empty {
            serde_json::Value::Null
        } else {
            walked(bytes).map_err(|_| unread())?;
            serde_json::from_slice(bytes).map_err(|_| unread())?
        };
        if value.is_null() {
            let none = (String::new(), "A non-empty request body is required.".to_string());
            return Err(Ok(vec![none, (parameter.to_string(), required(parameter))]));
        }
        if !value.is_object() {
            return Err(unread());
        }
        let mut value = value;
        let (mut errors, mut renamed) = (Errors::new(), false);
        check(&mut value, &Shape::Object(0), types, "", &mut errors, &mut renamed).map_err(|()| unread())?;
        if !errors.is_empty() {
            // A query value named after the parameter puts it before the keys.
            let prefixed = self.query.iter().any(|q| {
                q.split(['.', '[']).next().is_some_and(|first| first.eq_ignore_ascii_case(parameter))
            });
            if prefixed {
                for (key, _) in &mut errors {
                    *key = format!("{parameter}.{key}");
                }
            }
            in_order(&mut errors);
            return Err(Ok(errors));
        }
        if renamed {
            serde_json::from_value(value).map_err(|_| unread())
        } else {
            serde_json::from_slice(bytes).map_err(|_| unread())
        }
    }
}

/// [`RawBody`] in a controller without `[ApiController]`: what is not taken as
/// a body is answered with the status alone.
pub struct BareBody(pub RawBody);

impl<S: Send + Sync> FromRequest<S> for BareBody {
    type Rejection = Response;

    async fn from_request(req: Request, state: &S) -> Result<Self, Self::Rejection> {
        match RawBody::from_request(req, state).await {
            Ok(body) => Ok(Self(body)),
            Err(answer) => Err(answer.status().into_response()),
        }
    }
}

/// A string as `System.Text.Json` writes it when nothing is set: quotes,
/// `<>&'+` and backtick, controls and all that is not ASCII as `\uXXXX`.
fn dotnet_text(value: &str) -> String {
    let mut out = String::from("\"");
    for c in value.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\u{8}' => out.push_str("\\b"),
            '\t' => out.push_str("\\t"),
            '\n' => out.push_str("\\n"),
            '\u{c}' => out.push_str("\\f"),
            '\r' => out.push_str("\\r"),
            '"' | '<' | '>' | '&' | '\'' | '+' | '`' => out.push_str(&format!("\\u{:04X}", c as u32)),
            ' '..='~' => out.push(c),
            other => {
                let mut units = [0; 2];
                for unit in other.encode_utf16(&mut units) {
                    out.push_str(&format!("\\u{unit:04X}"));
                }
            }
        }
    }
    out.push('"');
    out
}

/// ASP.NET's model state, for the filter that answers with all of it: each
/// value that was bound, with its errors.
#[derive(Default)]
pub struct ModelState(Errors, Vec<String>);

impl ModelState {
    pub fn new() -> Self {
        Self::default()
    }

    /// A value was bound under this name and nothing is wrong with it.
    pub fn seen(&mut self, name: &str) {
        self.1.push(name.to_string());
    }

    fn error(&mut self, key: &str, message: String) {
        self.0.push((key.to_string(), message));
    }

    /// A `string`: missing and blank are both refused.
    pub fn required_string(&mut self, name: &str, given: &[&str]) -> String {
        match self.string(name, given) {
            Some(value) => value,
            None => {
                self.error(name, required(name));
                String::new()
            }
        }
    }

    /// A `string?`: blank is null.
    pub fn string(&mut self, name: &str, given: &[&str]) -> Option<String> {
        let first = given.first()?;
        self.seen(name);
        (!first.trim().is_empty()).then(|| first.to_string())
    }

    /// A number, or with `T = bool` a flag. A value .NET takes in another
    /// writing (`0x1F`) is refused here.
    pub fn value<T: std::str::FromStr + 'static>(&mut self, name: &str, given: &[&str], optional: bool) -> Option<T> {
        let first = given.first()?;
        self.seen(name);
        let text = first.trim();
        // What the answer quotes: every value given.
        let tried = given.iter().filter(|v| !v.is_empty()).copied().collect::<Vec<_>>().join(",");
        if text.is_empty() {
            if !optional {
                self.error(name, format!("The value '{tried}' is invalid."));
            }
            return None;
        }
        let value = bindable(text, std::any::TypeId::of::<T>())
            .then(|| text.parse().ok().or_else(|| text.to_ascii_lowercase().parse().ok()))
            .flatten();
        if value.is_none() {
            self.error(name, format!("The value '{tried}' is not valid."));
        }
        value
    }

    /// The body, or `None` with the reasons added.
    pub fn body<T: DeserializeOwned>(&mut self, body: &BareBody, types: Types, parameter: &str) -> Option<T> {
        match body.0.read(types, parameter) {
            Ok(value) => return Some(value),
            Err(Ok(errors)) => self.0.extend(errors),
            // .NET says where it stopped reading; that is not made here.
            Err(Err(_)) => {
                self.error("$", "The request body could not be read.".to_string());
                self.error(parameter, required(parameter));
            }
        }
        None
    }

    pub fn valid(&self) -> bool {
        self.0.is_empty()
    }

    /// 422 with every entry, a value without an error as an empty list.
    pub fn refused(&self) -> Response {
        let mut all: Vec<(String, Vec<&str>)> = Vec::new();
        let seen = self.1.iter().map(|key| (key, None));
        for (key, message) in seen.chain(self.0.iter().map(|(k, m)| (k, Some(m)))) {
            let at = all.iter().position(|(k, _)| k.to_uppercase() == key.to_uppercase());
            let at = at.unwrap_or_else(|| {
                all.push((key.clone(), Vec::new()));
                all.len() - 1
            });
            if let Some(message) = message {
                all[at].1.push(message);
            }
        }
        all.sort_by_cached_key(|(key, _)| place(key));
        let entries: Vec<String> = all
            .iter()
            .map(|(key, messages)| {
                let messages: Vec<String> = messages.iter().map(|m| dotnet_text(m)).collect();
                format!("{}:[{}]", dotnet_text(key), messages.join(","))
            })
            .collect();
        let body = format!("{{\"errors\":{{{}}}}}", entries.join(","));
        let kind = "application/json";
        (StatusCode::UNPROCESSABLE_ENTITY, [(header::CONTENT_TYPE, kind)], body).into_response()
    }
}

/// A form, which ASP.NET would also read values from.
pub fn is_form(headers: &axum::http::HeaderMap) -> bool {
    let kind = headers.get(header::CONTENT_TYPE).and_then(|v| v.to_str().ok()).unwrap_or("");
    let kind = kind.to_ascii_lowercase();
    kind.starts_with("application/x-www-form-urlencoded") || kind.starts_with("multipart/")
}

/// Whether ASP.NET could take one of `names` from this body: a form field of
/// the name comes before the route and the query. What is not read here (a
/// multipart body, another charset, more fields than ASP.NET takes) counts.
pub fn form_binds(headers: &axum::http::HeaderMap, body: &[u8], names: &[&str]) -> bool {
    if !is_form(headers) {
        return false;
    }
    let kind = headers.get(header::CONTENT_TYPE).and_then(|v| v.to_str().ok()).unwrap_or("");
    let kind = kind.to_ascii_lowercase().replace(['"', ' '], "");
    let plain = kind.starts_with("application/x-www-form-urlencoded")
        && (!kind.contains("charset=") || kind.contains("charset=utf-8"));
    let fields = || body.split(|b| *b == b'&').filter(|f| !f.is_empty());
    !plain
        || fields().count() > 1024
        || fields().any(|field| {
            let key = field.split(|b| *b == b'=').next().unwrap_or_default();
            let key: Vec<u8> = key.iter().map(|b| if *b == b'+' { b' ' } else { *b }).collect();
            let mut decoded = Vec::new();
            let mut at = 0;
            while let Some(byte) = key.get(at) {
                let hex = key
                    .get(at + 1..at + 3)
                    .filter(|_| *byte == b'%')
                    .and_then(|h| std::str::from_utf8(h).ok())
                    .filter(|h| h.bytes().all(|b| b.is_ascii_hexdigit()))
                    .and_then(|h| u8::from_str_radix(h, 16).ok());
                decoded.push(hex.unwrap_or(*byte));
                at += if hex.is_some() { 3 } else { 1 };
            }
            decoded.len() > 2048
                || !decoded.is_ascii()
                || names.iter().any(|name| {
                    decoded.get(..name.len()).is_some_and(|s| s.eq_ignore_ascii_case(name.as_bytes()))
                        && matches!(decoded.get(name.len()), None | Some(b'.' | b'['))
                })
        })
}

/// Every value of a query key, in order.
pub fn query_all<'a>(pairs: &'a [(String, String)], name: &str) -> Vec<&'a str> {
    pairs.iter().filter(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str()).collect()
}

/// Query keys are case-insensitive in ASP.NET.
pub fn query<'a>(pairs: &'a [(String, String)], name: &str) -> Option<&'a str> {
    pairs.iter().find(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str())
}

/// A route or query value. `status` is 404 for a route with a constraint,
/// which takes fewer writings than a value that is only bound.
pub fn parse<T: std::str::FromStr + 'static>(value: &str, status: StatusCode) -> AppResult<T> {
    let refused = || AppError::new(status, "Binding", value);
    let kind = std::any::TypeId::of::<T>();
    if !bindable(value.trim(), kind) {
        return Err(refused());
    }
    if status == StatusCode::BAD_REQUEST
        && let Some(written) = hexadecimal(value.trim(), kind)
    {
        return written.parse().map_err(|_| refused());
    }
    value.trim().parse().map_err(|_| refused())
}

/// False for what the reader here takes and ASP.NET does not: `urn:uuid:`,
/// `1_000`, `inf`, `NaN` and a number too large for the type.
fn bindable(value: &str, kind: std::any::TypeId) -> bool {
    let is = |other: std::any::TypeId| kind == other;
    if is(std::any::TypeId::of::<uuid::Uuid>()) {
        return !value.starts_with("urn:");
    }
    let single = is(std::any::TypeId::of::<f32>());
    if single || is(std::any::TypeId::of::<f64>()) {
        return json_number(value).is_some_and(|written| finite(&written, single).is_ok());
    }
    !is(std::any::TypeId::of::<rust_decimal::Decimal>()) || json_number(value).is_some()
}

/// `0x1F`, `#1F` and `&h1F` as .NET binds them to a whole number, written in
/// decimal: the bits of the type, so `0xFFFFFFFF` is an `int` of -1.
fn hexadecimal(value: &str, kind: std::any::TypeId) -> Option<String> {
    let digits = ["0x", "0X", "&h", "&H", "#"].iter().find_map(|start| value.strip_prefix(start))?;
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let bits = u64::from_str_radix(digits, 16).ok()?;
    #[allow(clippy::cast_possible_truncation, clippy::cast_possible_wrap)]
    let written = if kind == std::any::TypeId::of::<i32>() {
        (u32::try_from(bits).ok()? as i32).to_string()
    } else if kind == std::any::TypeId::of::<i64>() {
        (bits as i64).to_string()
    } else {
        return None;
    };
    Some(written)
}

pub fn datetime_min() -> chrono::DateTime<chrono::Utc> {
    chrono::NaiveDate::from_ymd_opt(1, 1, 1).unwrap_or_default().and_time(chrono::NaiveTime::MIN).and_utc()
}

pub fn date_min() -> chrono::NaiveDate {
    chrono::NaiveDate::from_ymd_opt(1, 1, 1).unwrap_or_default()
}

/// .NET `OrdinalIgnoreCase`: each character to its single upper case, so that
/// one character never becomes two.
pub fn ordinal_upper(text: &str) -> String {
    text.chars()
        .map(|c| {
            let mut upper = c.to_uppercase();
            match (upper.next(), upper.next()) {
                (Some(one), None) => one,
                _ => c,
            }
        })
        .collect()
}

/// `DateTime` input may have no offset; it is then read as UTC.
pub fn utc<'de, D: serde::Deserializer<'de>>(d: D) -> Result<chrono::DateTime<chrono::Utc>, D::Error> {
    let text = <String as serde::Deserialize>::deserialize(d)?;
    parse_utc(&text).ok_or_else(|| serde::de::Error::custom("bad date"))
}

pub fn utc_opt<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> Result<Option<chrono::DateTime<chrono::Utc>>, D::Error> {
    match <Option<String> as serde::Deserialize>::deserialize(d)? {
        Some(text) => parse_utc(&text).map(Some).ok_or_else(|| serde::de::Error::custom("bad date")),
        None => Ok(None),
    }
}

pub fn parse_utc(text: &str) -> Option<chrono::DateTime<chrono::Utc>> {
    text.parse()
        .ok()
        .or_else(|| text.parse::<chrono::NaiveDateTime>().ok().map(|n| n.and_utc()))
}

/// `UseCors` with any origin, header and method, as ASP.NET's `CorsMiddleware`
/// answers: nothing without `Origin`, a preflight ends here with 204.
pub async fn cors_any(req: Request, next: Next) -> Response {
    if !req.headers().contains_key(header::ORIGIN) {
        return next.run(req).await;
    }
    let any = axum::http::HeaderValue::from_static("*");
    let wanted = req.headers().get(header::ACCESS_CONTROL_REQUEST_METHOD).cloned();
    if req.method() == axum::http::Method::OPTIONS && let Some(method) = wanted {
        let asked: Vec<&str> = req
            .headers()
            .get_all(header::ACCESS_CONTROL_REQUEST_HEADERS)
            .iter()
            .filter_map(|v| v.to_str().ok())
            .flat_map(|v| v.split(','))
            .map(str::trim)
            .filter(|name| !name.is_empty())
            .collect();
        let asked = axum::http::HeaderValue::from_str(&asked.join(",")).ok();
        let mut answer = StatusCode::NO_CONTENT.into_response();
        let headers = answer.headers_mut();
        headers.insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, any);
        headers.insert(header::ACCESS_CONTROL_ALLOW_METHODS, method);
        if let Some(asked) = asked.filter(|v| !v.is_empty()) {
            headers.insert(header::ACCESS_CONTROL_ALLOW_HEADERS, asked);
        }
        return answer;
    }
    let mut answer = next.run(req).await;
    answer.headers_mut().insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, any);
    answer
}

/// What stands before the routes, as in ASP.NET: the refusals of its server,
/// its host filtering, and its way of finding a route.
pub async fn front(
    hosts: &'static [&'static str],
    routes: &'static [&'static str],
    mut request: Request,
    next: Next,
) -> Response {
    // Kestrel takes no NUL in a path.
    if request.uri().path().contains("%00") {
        return StatusCode::BAD_REQUEST.into_response();
    }
    if !hosts.is_empty() && !host_allowed(&request, hosts) {
        let body = "<!DOCTYPE HTML PUBLIC \"-//W3C//DTD HTML 4.01//EN\"\"http://www.w3.org/TR/html4/strict.dtd\">\r\n<HTML><HEAD><TITLE>Bad Request</TITLE>\r\n<META HTTP-EQUIV=\"Content-Type\" Content=\"text/html; charset=us-ascii\"></ HEAD >\r\n<BODY><h2>Bad Request - Invalid Hostname</h2>\r\n<hr><p>HTTP Error 400. The request hostname is invalid.</p>\r\n</BODY></HTML>";
        return (StatusCode::BAD_REQUEST, [(header::CONTENT_TYPE, "text/html")], body).into_response();
    }
    // Kestrel takes `.` and `..` out of a path before it is routed; here such a
    // path is no route, so neither is ever a route value.
    let dots = |part: &str| matches!(unescaped(part).as_slice(), b"." | b"..");
    if request.uri().path().split('/').any(dots) {
        return StatusCode::NOT_FOUND.into_response();
    }
    // ASP.NET matches no route with an empty segment; here `{name}` would take
    // one, so such a request is sent to an address no route has.
    let inner = request.uri().path().strip_prefix('/').unwrap_or_default();
    let inner = inner.strip_suffix('/').unwrap_or(inner);
    let empty = !inner.is_empty() && inner.split('/').any(str::is_empty);
    let found = routed(request.uri().path(), routes);
    let found = found.or_else(|| empty.then(|| "/-".repeat(64)));
    if let Some(path) = found {
        let mut parts = request.uri().clone().into_parts();
        let whole = match request.uri().query() {
            Some(query) => format!("{path}?{query}"),
            None => path,
        };
        if let Ok(whole) = whole.parse() {
            parts.path_and_query = Some(whole);
            if let Ok(uri) = axum::http::Uri::from_parts(parts) {
                *request.uri_mut() = uri;
            }
        }
    }
    next.run(request).await
}

/// `HostFilteringMiddleware` with the names of `AllowedHosts`, and what
/// Kestrel refuses before it: two hosts, a host that is not the one of an
/// address written in full, a port that is no number.
fn host_allowed(request: &Request, hosts: &[&str]) -> bool {
    let mut given = request.headers().get_all(header::HOST).iter();
    let (first, second) = (given.next(), given.next());
    let Some(value) = first else {
        // HTTP/1.0 may be without; an empty host is allowed.
        return request.version() == axum::http::Version::HTTP_10;
    };
    let Ok(value) = value.to_str() else {
        return false;
    };
    let other = request.uri().authority().is_some_and(|a| !a.as_str().eq_ignore_ascii_case(value));
    if second.is_some() || other {
        return false;
    }
    if value.is_empty() {
        return true;
    }
    let (name, port) = match value.find(']') {
        Some(end) => {
            let (name, rest) = value.split_at(end + 1);
            match rest.strip_prefix(':') {
                Some(port) => (name, Some(port)),
                None if rest.is_empty() => (name, None),
                None => return false,
            }
        }
        None => match value.split_once(':') {
            Some((name, port)) => (name, Some(port)),
            None => (value, None),
        },
    };
    if port.is_some_and(|p| p.is_empty() || !p.bytes().all(|b| b.is_ascii_digit())) {
        return false;
    }
    let name = name.as_bytes();
    hosts.iter().any(|pattern| {
        let pattern = pattern.as_bytes();
        match pattern.strip_prefix(b"*") {
            Some(below) if below.starts_with(b".") => {
                name.len() >= pattern.len()
                    && name
                        .get(name.len() - below.len()..)
                        .is_some_and(|end| end.eq_ignore_ascii_case(below))
            }
            _ => name.eq_ignore_ascii_case(pattern),
        }
    })
}

/// The path written as the route it means is registered: ASP.NET compares the
/// fixed parts without regard to case and takes one `/` at the end, and gives
/// a route value decoded except for `%2F`. `None`: no route means it.
fn routed(path: &str, routes: &[&str]) -> Option<String> {
    let rest = path.strip_prefix('/')?;
    let whole: Vec<&str> = rest.split('/').collect();
    let short = match rest.strip_suffix('/') {
        Some(short) if !short.ends_with('/') => short.split('/').collect(),
        _ => whole.clone(),
    };
    // 0 a fixed part, 1 a value, 2 the rest; the lowest wins.
    let mut best: Option<(Vec<u8>, String)> = None;
    for route in routes {
        let wanted: Vec<&str> = route.strip_prefix('/').unwrap_or(route).split('/').collect();
        let all = wanted.last().is_some_and(|w| w.starts_with("{*"));
        // A rest keeps its last `/`.
        let given = if all && whole.len() > wanted.len() - 1 && short.len() >= wanted.len() {
            &whole
        } else {
            &short
        };
        let fits = if all { given.len() >= wanted.len() } else { given.len() == wanted.len() };
        if !fits {
            continue;
        }
        let mut rank = Vec::new();
        let mut out = String::new();
        let mut same = true;
        for (at, part) in given.iter().enumerate() {
            let want = wanted.get(at).or(wanted.last()).copied().unwrap_or("");
            out.push('/');
            if want.starts_with('{') {
                let rest = want.starts_with("{*");
                same &= rest || !part.is_empty();
                rank.push(if rest { 2 } else { 1 });
                out.push_str(&route_value(part));
            } else {
                same &= unescaped(part).eq_ignore_ascii_case(want.as_bytes());
                rank.push(0);
                out.push_str(want);
            }
        }
        if same && best.as_ref().is_none_or(|(found, _)| rank < *found) {
            best = Some((rank, out));
        }
    }
    best.map(|(_, out)| out)
}

/// A segment decoded as Kestrel decodes a path: `%2F`, what is no UTF-8 and
/// what is no code stay as written.
fn unescaped(segment: &str) -> Vec<u8> {
    let bytes = segment.as_bytes();
    let code = |at: usize| -> Option<u8> {
        let hex = |b: &u8| char::from(*b).to_digit(16);
        let [b'%', high, low] = bytes.get(at..at + 3)? else {
            return None;
        };
        u8::try_from(hex(high)? * 16 + hex(low)?).ok().filter(|b| *b != b'/')
    };
    let mut out = Vec::new();
    let mut at = 0;
    while at < bytes.len() {
        let mut run = Vec::new();
        let start = at;
        while let Some(byte) = code(at) {
            run.push(byte);
            at += 3;
        }
        if run.is_empty() {
            out.extend(bytes.get(at));
            at += 1;
            continue;
        }
        let mut done = 0;
        while let Some(left) = run.get(done..).filter(|l| !l.is_empty()) {
            let (valid, bad) = match std::str::from_utf8(left) {
                Ok(_) => (left.len(), 0),
                Err(e) => (e.valid_up_to(), e.error_len().unwrap_or(left.len() - e.valid_up_to())),
            };
            out.extend(left.get(..valid).unwrap_or_default());
            let from = start + (done + valid) * 3;
            out.extend(bytes.get(from..from + bad * 3).unwrap_or_default());
            done += valid + bad;
        }
    }
    out
}

/// The value written so that Axum decodes it to what Kestrel gives.
fn route_value(segment: &str) -> String {
    let mut out = String::new();
    for byte in unescaped(segment) {
        if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) {
            out.push(char::from(byte));
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

/// Set by the routes whose C# gives the request's token to every step: only
/// those end when the caller goes away.
#[derive(Clone, Default)]
struct EndsWithCaller(std::sync::Arc<std::sync::atomic::AtomicBool>);

/// Dropped when the caller hangs up, or when the answer is ready, where it
/// does nothing.
struct Caller(EndsWithCaller, tokio::task::AbortHandle);

impl Drop for Caller {
    fn drop(&mut self) {
        // Ending the task drops an open transaction, which rolls back.
        if self.0.0.load(std::sync::atomic::Ordering::SeqCst) {
            self.1.abort();
        }
    }
}

pub async fn ends_with_caller(req: Request, next: Next) -> Response {
    if let Some(ends) = req.extensions().get::<EndsWithCaller>() {
        ends.0.store(true, std::sync::atomic::Ordering::SeqCst);
    }
    next.run(req).await
}

/// Turns a panic (stub, divide by zero, index out of range) into a 500.
pub async fn catch_panic(mut req: Request, next: Next) -> Response {
    let ends = EndsWithCaller::default();
    req.extensions_mut().insert(ends.clone());
    // Its own task: it runs to its end unless the route says otherwise.
    let task = tokio::spawn(next.run(req));
    let _caller = Caller(ends, task.abort_handle());
    match task.await {
        Ok(response) => response,
        Err(error) => {
            tracing::error!(%error, "request panicked");
            let said = error.try_into_panic().ok().and_then(|p| {
                let text = p.downcast_ref::<&str>().map(|s| (*s).to_string());
                text.or_else(|| p.downcast_ref::<String>().cloned())
            });
            // A function that is not converted says so: `unimplemented!("BE-..")`.
            if said.is_some_and(|s| s.starts_with("not implemented: BE-")) {
                problem(StatusCode::NOT_IMPLEMENTED)
            } else {
                AppError::internal("Panic").into_response()
            }
        }
    }
}

// A start check of the set-up that was read: the program stops with a message.
pub fn refuse_start(why: &str) -> ! {
    eprintln!("Start stopped: {why}");
    std::process::exit(1);
}

// Whether a setting of this section comes from the environment.
pub fn environment_sets(section: &str) -> bool {
    let start = format!("{}__", section.to_ascii_lowercase());
    std::env::vars_os().any(|(name, _)| name.to_string_lossy().to_ascii_lowercase().starts_with(&start))
}
```

**JSON text (row 2919).** Every JSON answer is written by the module
`net_json`, added to the end of `conv_runtime.rs` from
`crates/conv-backend/src/rustgen/templates/conv_json.rs`: the text
System.Text.Json writes with ASP.NET's defaults. Characters outside the basic
plane and those .NET does not class as printable are `\uXXXX` (capital hex);
`<>&'+` stay. A date keeps at most 7 digits of a second and no zeros at the
end; a `TimeOnly` with a fraction keeps all 7; a `DateTimeOffset` in UTC ends
`+00:00`. A `double` below 1E-04 or from 1E+17 (`float`: 1E+09) has an
exponent; `3.0` is `3`; a number that is not finite is a 500. A `decimal`
keeps its scale. Not the same: the order of a dictionary's keys (.NET keeps
the order they were added). Judge: `spikes/b2q/run.sh`, part `json`.

## Sources for [doc]
learn.microsoft.com, read 2026-12-22: System.Text.Json `configure-options`, `customize-properties`; C# `checked-and-unchecked`; `System.Math.Round`; ASP.NET Core `fundamentals/routing`, `web-api/`, `web-api/advanced/formatting`, `mvc/models/validation`.

## 7. What a model is told (holes)
One JSON object per function: `language`, `signature`, `context`, `keep_names`, `source`, `errors`. Every prompt is saved as `.converter/prompts/<sha256>.json` in the output.

`context` lines, one entry per line: the file's `use` lines, `self.<field>: <type>`, then `type:` (fields of every touched type under their Rust names, enum variants), `constructor:` (struct literal, exception `new`), `static:`, `property:` (properties that are methods), `call:` (exact names and signatures), `available:` (crates, errors, traits, decimal and rounding), `usage:` (one way to write each dependency). Names, types and signatures only, no start values or settings.

Source comments are removed. A string literal that looks secret (a secret word on its line, a connection string, a key, a long opaque token) goes out as `__SECRET_n__`, in the prompt, the saved file and the cached reply; the value is put back only where the reply has the placeholder as a whole literal. This is a pattern test: a short or ordinary-looking secret is not caught.
