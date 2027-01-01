# Expected answer key (independent of the converter)

The converter parses C# with tree-sitter. This key was made without it, without any converter code.

| File | Source | How it was made |
|---|---|---|
| `mini.json` | `fixtures/csharp/mini` | Written by hand, then compared with both tools below |
| `sample-realworld.json` | `gothinkster/aspnetcore-realworld-example-app` at `0b3599256ed4acbf839f10d5cc265f09f942135e` | Method A, compared with method B |

`fixtures/csharp/broken/` has no key: the expected result is warnings and no crash.

- Method A: `tools/roslyn`, syntax trees from the Roslyn that ships in the .NET SDK. Parse only.
- Method B: `tools/scan.py`, a text scanner (strips comments and strings, matches braces).
- `tools/compare.py` lists what only one method found.

## Counting rules
- Files: every `*.cs`, except anything under `bin/`, `obj/` or `.git/`.
- Types: each class, record, record struct, struct, interface, enum, delegate declaration, nested ones included, named `Outer.Inner` (no namespace). A partial type counts once per declaration.
- Methods: every declared method, including interface signatures, abstract, static, expression-bodied and explicit interface methods, operators and destructors. Each overload counts.
- Constructors: written instance and static constructors, counted apart from methods. Implicit ones do not count.
- Primary constructors (`record X(...)`, `class X(...)`) are stored as `primaryConstructor` and do not count.
- Local functions: listed apart in `localFunctions`, not in `methods`. Includes those in top-level statements.
- Lambdas and anonymous delegates: not counted.
- Accessors (property, indexer, event): not counted. Expression-bodied properties are properties, not methods.
- Top-level statements make no class and no method; `topLevelStatements` marks the file.
- `params` are type names as written, without spaces, attributes, modifiers, names or defaults.

The sample key also has `group` per file (`app` = `src/`, `tests`, `build`) and `totalsByGroup`.

## Redo (from the repo root)
```
S=fixtures/cache/aspnetcore-realworld-example-app; E=fixtures/expected; W=$(mktemp -d)
cp $E/tools/roslyn/* $W/ && mkdir $W/none && dotnet build $W --source $W/none -o $W/out   # outside the repo, no downloads
dotnet $W/out/roslyn.dll $S > $W/a.json
python3 -I $E/tools/scan.py $S > $W/b.json
python3 -I $E/tools/compare.py $W/a.json $W/b.json
python3 -I $E/tools/build_key.py --check $E/sample-realworld.json
```
