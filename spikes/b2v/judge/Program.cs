// One line in: "<type>\t<body>". One line out: what .NET does with that body.
using System.Globalization;
using System.Text;
using System.Text.Encodings.Web;
using System.Text.Json;
using FluentValidation;
using Shop;

CultureInfo.DefaultThreadCurrentCulture = CultureInfo.InvariantCulture;
CultureInfo.DefaultThreadCurrentUICulture = CultureInfo.InvariantCulture;
var web = new JsonSerializerOptions(JsonSerializerDefaults.Web) { MaxDepth = 32 };
var plain = new JsonSerializerOptions { Encoder = JavaScriptEncoder.UnsafeRelaxedJsonEscaping };
var stdout = new StreamWriter(Console.OpenStandardOutput(), new UTF8Encoding(false));
using var stdin = new StreamReader(Console.OpenStandardInput(), Encoding.UTF8);

string Run<T>(IValidator<T> validator, string body)
{
    T? message;
    try { message = JsonSerializer.Deserialize<T>(body, web); }
    catch (JsonException) { return "unread"; }
    if (message is null) return "unread";
    try
    {
        var result = validator.Validate(message);
        return JsonSerializer.Serialize(
            result.Errors.Select(e => new[] { e.PropertyName, e.ErrorMessage }), plain);
    }
    catch (NullReferenceException) { return "null reference"; }
}

// What the setters of `Article` stored and flagged.
string Bound(string body)
{
    Change? message;
    try { message = JsonSerializer.Deserialize<Change>(body, web); }
    catch (JsonException) { return "unread"; }
    if (message is null) return "unread";
    var a = message.Article;
    if (a is null) return "{}";
    var stored = new Dictionary<string, object?>
    {
        ["body"] = a.Body, ["tagList"] = a.TagList, ["title"] = a.Title, ["bio"] = a.Bio,
        ["tagListSet"] = a.TagListSet, ["titleSet"] = a.TitleSet,
    };
    return JsonSerializer.Serialize(stored, plain);
}

while (stdin.ReadLine() is { } line)
{
    var parts = line.Split('\t', 2);
    stdout.WriteLine(parts[0] switch
    {
        "Register" => Run(new RegisterValidator(), parts[1]),
        "Names" => Run(new NamesValidator(), parts[1]),
        "Suffix" => Run(new SuffixValidator(), parts[1]),
        "Pattern" => Run(new PatternValidator(), parts[1]),
        "Basket" => Run(new BasketValidator(), parts[1]),
        "Stops" => Run(new StopsValidator(), parts[1]),
        "Deep" => Run(new DeepValidator(), parts[1]),
        "Change" => Run(new ChangeValidator(), parts[1]),
        "Bind" => Bound(parts[1]),
        _ => "no such type",
    });
}
stdout.Flush();
