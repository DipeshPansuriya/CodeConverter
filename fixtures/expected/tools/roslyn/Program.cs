// Method A: Roslyn syntax trees only. The scanned sources are parsed, never compiled or run.
using System.Text.Json;
using Microsoft.CodeAnalysis;
using Microsoft.CodeAnalysis.CSharp;
using Microsoft.CodeAnalysis.CSharp.Syntax;

var root = Path.GetFullPath(args[0]);
var skip = new[] { "bin", "obj", ".git" };
var files = Directory.EnumerateFiles(root, "*.cs", SearchOption.AllDirectories)
    .Select(p => Path.GetRelativePath(root, p).Replace('\\', '/'))
    .Where(p => !p.Split('/').SkipLast(1).Any(skip.Contains))
    .OrderBy(p => p, StringComparer.Ordinal);

static string Squash(TypeSyntax t) => t == null ? "" : string.Concat(t.DescendantTokens().Select(x => x.Text));
static List<string> Params(BaseParameterListSyntax l) => l.Parameters.Select(p => Squash(p.Type)).ToList();
static string Dotted(SyntaxNode n) => string.Join(".", n.AncestorsAndSelf().OfType<BaseTypeDeclarationSyntax>().Reverse().Select(t => t.Identifier.Text));

var output = new List<object>();
var errors = 0;
foreach (var path in files)
{
    var tree = CSharpSyntaxTree.ParseText(File.ReadAllText(Path.Combine(root, path)), new CSharpParseOptions(LanguageVersion.Preview));
    errors += tree.GetDiagnostics().Count(d => d.Severity == DiagnosticSeverity.Error);
    var unit = tree.GetCompilationUnitRoot();
    var types = new List<Dictionary<string, object>>();
    foreach (var node in unit.DescendantNodes())
    {
        if (node is DelegateDeclarationSyntax d)
        {
            var outer = d.Parent is BaseTypeDeclarationSyntax p ? Dotted(p) + "." : "";
            types.Add(new() { ["name"] = outer + d.Identifier.Text, ["kind"] = "delegate", ["methods"] = new List<object>(), ["constructors"] = new List<object>() });
        }
        if (node is not BaseTypeDeclarationSyntax type) continue;
        var kind = type switch
        {
            RecordDeclarationSyntax r => r.ClassOrStructKeyword.IsKind(SyntaxKind.StructKeyword) ? "record struct" : "record",
            ClassDeclarationSyntax => "class",
            InterfaceDeclarationSyntax => "interface",
            StructDeclarationSyntax => "struct",
            EnumDeclarationSyntax => "enum",
            _ => type.Kind().ToString()
        };
        var methods = new List<object>();
        var ctors = new List<object>();
        var entry = new Dictionary<string, object> { ["name"] = Dotted(type), ["kind"] = kind, ["methods"] = methods, ["constructors"] = ctors };
        if (type is TypeDeclarationSyntax td)
        {
            if (td.ParameterList != null) entry["primaryConstructor"] = Params(td.ParameterList);
            foreach (var m in td.Members)
            {
                switch (m)
                {
                    case MethodDeclarationSyntax x: methods.Add(new { name = x.Identifier.Text, @params = Params(x.ParameterList) }); break;
                    case ConstructorDeclarationSyntax x: ctors.Add(new { name = x.Identifier.Text, @params = Params(x.ParameterList) }); break;
                    case OperatorDeclarationSyntax x: methods.Add(new { name = "operator " + x.OperatorToken.Text, @params = Params(x.ParameterList) }); break;
                    case ConversionOperatorDeclarationSyntax x: methods.Add(new { name = "operator " + Squash(x.Type), @params = Params(x.ParameterList) }); break;
                    case DestructorDeclarationSyntax x: methods.Add(new { name = "~" + x.Identifier.Text, @params = Params(x.ParameterList) }); break;
                }
            }
        }
        if (type is EnumDeclarationSyntax e) entry["members"] = e.Members.Select(m => m.Identifier.Text).ToList();
        types.Add(entry);
    }
    var locals = unit.DescendantNodes().OfType<LocalFunctionStatementSyntax>().Select(f =>
    {
        var m = f.Ancestors().OfType<MemberDeclarationSyntax>().FirstOrDefault(a => a is BaseMethodDeclarationSyntax or BasePropertyDeclarationSyntax);
        var inside = m switch
        {
            MethodDeclarationSyntax x => Dotted(x) + "." + x.Identifier.Text,
            ConstructorDeclarationSyntax x => Dotted(x) + "." + x.Identifier.Text,
            null => "<top-level>",
            _ => Dotted(m)
        };
        return new { name = f.Identifier.Text, @params = Params(f.ParameterList), inside };
    }).ToList();
    output.Add(new { path, types, localFunctions = locals, topLevelStatements = unit.Members.OfType<GlobalStatementSyntax>().Any() });
}
Console.Error.WriteLine($"syntax errors: {errors}");
Console.WriteLine(JsonSerializer.Serialize(output));
