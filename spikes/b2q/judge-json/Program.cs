// What MVC writes for one value: its own options, taken from its own formatter.
// `table` prints the UTF-16 units it escapes, for the table of the Rust writer.
using System.Reflection;
using System.Text;
using System.Text.Encodings.Web;
using System.Text.Json;
using Microsoft.AspNetCore.Mvc;
using Microsoft.AspNetCore.Mvc.Formatters;

Console.OutputEncoding = new UTF8Encoding(false);
var create = typeof(SystemTextJsonOutputFormatter)
    .GetMethod("CreateFormatter", BindingFlags.NonPublic | BindingFlags.Static)!;
var options = ((SystemTextJsonOutputFormatter)create.Invoke(null, [new JsonOptions()])!).SerializerOptions;

if (args is ["table"])
{
    var escaped = new List<(int, int)>();
    for (var c = 0x7F; c <= 0xFFFF; c++)
    {
        if (c is >= 0xD800 and <= 0xDFFF) continue;
        if (JsonSerializer.Serialize(((char)c).ToString(), options).Length == 3) continue;
        if (escaped.Count > 0 && escaped[^1].Item2 == c - 1) escaped[^1] = (escaped[^1].Item1, c);
        else escaped.Add((c, c));
    }
    foreach (var (from, to) in escaped) Console.WriteLine($"(0x{from:X4}, 0x{to:X4}),");
    return;
}

void Say<T>(string name, T value) => Console.WriteLine($"{name}\t{JsonSerializer.Serialize(value, options)}");

// Every code point, 512 a line: all escaping, not a sample.
for (var start = 0; start <= 0x10FFFF; start += 512)
{
    var text = new StringBuilder();
    for (var c = start; c < start + 512; c++)
        if (c is < 0xD800 or > 0xDFFF) text.Append(char.ConvertFromUtf32(c));
    Say($"units{start:X}", text.ToString());
}

Say("ascii", "plain text");
Say("html", "<a href='x'>&+</a>");
Say("quotes", "say \"no\" \\ a/b `c`");
Say("controls", "\0\b\t\n\f\r\u001f\u007f");
Say("latin", "é ñ ü ß Ω ж 漢字 ગુજરાતી");
Say("emoji", "😀👨‍👩‍👧 𝔸");
Say("spaces", "\u00a0\u2028\u2029\u3000\ufeff\u200b\ue000\uffff");
Say("empty", "");
Say("char", 'é');

var day = new DateTime(2024, 3, 5, 7, 8, 9, DateTimeKind.Utc);
long[] ticks = [0, 1_000_000, 1_200_000, 1_230_000, 1_234_000, 1_234_500, 1_234_560, 1_234_567, 10, 1_000, 9_999_990];
foreach (var t in ticks) Say($"utc{t}", day.AddTicks(t));
foreach (var t in ticks) Say($"offset{t}", new DateTimeOffset(2024, 3, 5, 7, 8, 9, new TimeSpan(5, 30, 0)).AddTicks(t));
Say("offsetZero", new DateTimeOffset(2024, 3, 5, 7, 8, 9, TimeSpan.Zero));
Say("offsetBelow", new DateTimeOffset(1969, 12, 31, 23, 59, 59, new TimeSpan(-8, 0, 0)));
Say("first", new DateTime(1, 1, 1, 0, 0, 0, DateTimeKind.Utc));
Say("date", new DateOnly(2024, 3, 5));
Say("dateEarly", new DateOnly(33, 1, 2));
foreach (var t in ticks) Say($"time{t}", new TimeOnly(7, 8, 9).Add(TimeSpan.FromTicks(t)));
Say("midnight", new TimeOnly(0, 0));

string[] decimals = ["0", "1", "1.0", "1.50", "0.00", "-12.340", "0.0000001", "79228162514264337593543950335", "12345678901234.5678"];
foreach (var d in decimals) Say($"decimal{d}", decimal.Parse(d, System.Globalization.CultureInfo.InvariantCulture));

double[] doubles = [0, -0.0, 1, -1, 1.5, 0.1, 100, 1e14, 1e15, 1e16, 1e17, 1e20, 1e21, 1e300, 1e-4, 1e-5, 1e-6, 1e-7,
    123456.789, 1234567890123456.7, 12345678901234568, 1.0 / 3, double.Epsilon, double.MaxValue, double.MinValue, 0.00001234];
foreach (var d in doubles) Say($"double{BitConverter.DoubleToInt64Bits(d):X}", d);
float[] floats = [0f, 1f, 1.5f, 0.1f, 1e6f, 1e7f, 1e8f, 1e9f, 1e10f, 1e-4f, 1e-5f, 123456.78f, 16777216f, float.MaxValue];
foreach (var f in floats) Say($"float{BitConverter.SingleToInt32Bits(f):X}", f);

Say("long", long.MaxValue);
Say("ulong", ulong.MaxValue);
Say("min", int.MinValue);
Say("bool", true);
Say("guid", Guid.Parse("0f8fad5b-d9cb-469f-a165-70867728950e"));
Say("enumNumber", Colour.Blue);
Say("enumName", Size.Large);
Say("keys", new Dictionary<string, int> { ["Upper Key <é>"] = 1 });
Say("keyNumber", new Dictionary<int, string?> { [-7] = null });
Say("emptyMap", new Dictionary<string, int>());
Say("list", new List<DateTime> { day.AddTicks(1_200_000), day });
Say("mapDates", new Dictionary<string, DateTimeOffset?> { ["a"] = new DateTimeOffset(day.AddTicks(50)) });
Say("row", new Row(null, day.AddTicks(1_200_000), null, 2.50m, 3.0, [null, "é"], null, new Row(null, day, 1.5f, 0m, -0.5, [], Colour.Red, null)));
Say("nothing", (string?)null);

enum Colour { Red, Blue = 5 }
[System.Text.Json.Serialization.JsonConverter(typeof(System.Text.Json.Serialization.JsonStringEnumConverter))]
enum Size { Small, Large }
record Row(string? Name, DateTime CreatedAt, float? Ratio, decimal Price, double Score, List<string?> Tags, Colour? Colour, Row? Next);
