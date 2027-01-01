// Row 2930: the judge of the built queries. EF Core makes and seeds a throwaway
// database, then runs the same C#. built_main.rs holds the same calls.
using System.Data;
using System.Data.Common;
using System.Text.Encodings.Web;
using System.Text.Json;
using Microsoft.EntityFrameworkCore;
using Microsoft.EntityFrameworkCore.Diagnostics;
using Shop;

var engine = args[0];
var address = Explicit.Address(args[1]);
var options = new DbContextOptionsBuilder<ShopContext>();
var text = engine == "sqlserver-text";
var capture = new Capture();
if (text) options.UseSqlServer("Server=.;Database=none").AddInterceptors(capture, new Closed());
else if (engine == "sqlite") options.UseSqlite(address);
else if (engine == "postgres") options.UseNpgsql(address);
else
{
    Explicit.Entities = ["Person", "Entry"];
    options.UseSqlServer(address).ReplaceService<Microsoft.EntityFrameworkCore.Infrastructure.IModelCustomizer, Explicit>();
}
if (!text)
{
    using var db = new ShopContext(options.Options);
    db.Database.EnsureCreated();
    db.People.AddRange(
        new Person { PersonId = 1, Name = "amit", Bio = "a" },
        new Person { PersonId = 2, Name = "Zoë" },
        new Person { PersonId = 3, Name = null, Bio = "unnamed" },
        new Person { PersonId = 4, Name = "" });
    db.SaveChanges();
    string[] titles = ["apple", "Apple", "APPLE", "apple ", "éclair", "Éclair", "e\u0301clair", "हिन्दी", "it's", "say \"hi\"", "100%", "a_b", "axb", "", "_x"];
    string?[] notes = ["a", null, "", "a", "A", null, "हिन्दी", "it's", "%", "_", "a", null, "say \"hi\"", "a ", "b"];
    int?[] owners = [1, 2, null, 3, 1, 2, 1, null, 4, 2, 1, 3, null, 1, 2];
    for (var i = 0; i < titles.Length; i++)
        db.Entries.Add(new Entry { EntryId = i + 1, Title = titles[i], Note = notes[i], Rank = i % 4, Hidden = i % 5 == 0, OwnerId = owners[i] });
    db.SaveChanges();
    foreach (var (id, words) in new (int, string[])[]
    {
        (1, ["red", "blue"]), (2, ["RED"]), (3, [""]), (4, ["red"]), (5, ["हिन्दी", "red"]), (6, ["%", "_"]),
        (7, ["it's", "say \"hi\""]), (8, engine == "sqlserver" ? ["Apple"] : []), (9, engine == "sqlserver" ? ["apple "] : ["apple ", "Apple", "apple"]), (10, ["éclair"]), (11, ["100%", "a_b"]), (12, ["red", "blue", "green"]),
    })
        foreach (var w in words)
        {
            db.Marks.Add(new Mark { EntryId = id, Word = w });
            db.SaveChanges();
        }
    foreach (var (entry, person) in new[] { (1, 1), (1, 2), (1, 3), (2, 1), (5, 2), (7, 1), (12, 1), (12, 2) })
        db.Likes.Add(new Like { EntryId = entry, PersonId = person });
    db.SaveChanges();
}

// As a controller writes it.
var web = new JsonSerializerOptions(JsonSerializerOptions.Web) { Encoder = JavaScriptEncoder.UnsafeRelaxedJsonEscaping };
string Json<T>(T value) => JsonSerializer.Serialize(value, web);

async Task Call(string label, Func<ReadsController, Task<string>> run)
{
    using var db = new ShopContext(options.Options);
    capture.Label = label;
    string result;
    try { result = await run(new ReadsController(db)); }
    catch (DbException) { result = "database error"; }
    catch (Exception e) { result = e.GetType().Name; }
    Console.WriteLine(text ? "" : $"{label}: {result}");
}

await Call("search none", async c => Json(await c.Search(null, null, null, null, null, null, null, null)));
await Call("search none as 1", async c => Json(await c.Search(null, null, null, null, null, null, null, 1)));
await Call("search title", async c => Json(await c.Search("apple", null, null, null, null, null, null, null)));
await Call("search note", async c => Json(await c.Search(null, "a", null, null, null, null, null, null)));
await Call("search word", async c => Json(await c.Search(null, null, "red", null, null, null, null, null)));
await Call("search owner", async c => Json(await c.Search(null, null, null, "amit", null, null, null, null)));
await Call("search liker", async c => Json(await c.Search(null, null, null, null, "Zoë", null, null, 2)));
await Call("search title+note", async c => Json(await c.Search("apple", "a", null, null, null, null, null, null)));
await Call("search word+owner", async c => Json(await c.Search(null, null, "red", "amit", null, null, null, null)));
await Call("search word+liker", async c => Json(await c.Search(null, null, "red", null, "amit", null, null, null)));
await Call("search three", async c => Json(await c.Search(null, "a", "red", "amit", null, null, null, 1)));
await Call("search all five", async c => Json(await c.Search("apple", "a", "red", "amit", "amit", null, null, 1)));
await Call("search blank", async c => Json(await c.Search("", " ", "  ", "", "\t", null, null, null)));
await Call("search hindi", async c => Json(await c.Search(null, null, "हिन्दी", null, null, null, null, null)));
await Call("search nothing", async c => Json(await c.Search(null, null, "nothing", null, null, null, null, null)));
await Call("search page", async c => Json(await c.Search(null, null, null, null, null, 2, 2, 1)));
await Call("search beyond", async c => Json(await c.Search(null, null, null, null, null, null, 100, null)));
await Call("search take 0", async c => Json(await c.Search(null, null, null, null, null, 0, null, null)));
await Call("search negative take", async c => Json(await c.Search(null, null, null, null, null, -1, null, null)));
await Call("search negative skip", async c => Json(await c.Search(null, null, null, null, null, null, -2, null)));
await Call("ByTitle None", async c => Json(await c.ByTitle(null)));
await Call("ByTitle ''", async c => Json(await c.ByTitle("")));
await Call("ByTitle 'apple'", async c => Json(await c.ByTitle("apple")));
await Call("ByTitle 'Apple'", async c => Json(await c.ByTitle("Apple")));
await Call("ByTitle 'APPLE'", async c => Json(await c.ByTitle("APPLE")));
await Call("ByTitle 'apple '", async c => Json(await c.ByTitle("apple ")));
await Call("ByTitle 'éclair'", async c => Json(await c.ByTitle("éclair")));
await Call("ByTitle 'Éclair'", async c => Json(await c.ByTitle("Éclair")));
await Call("ByTitle 'e\u0301clair'", async c => Json(await c.ByTitle("e\u0301clair")));
await Call("ByTitle 'हिन्दी'", async c => Json(await c.ByTitle("हिन्दी")));
await Call("ByTitle \"it's\"", async c => Json(await c.ByTitle("it's")));
await Call("ByTitle 'say \"hi\"'", async c => Json(await c.ByTitle("say \"hi\"")));
await Call("ByTitle '100%'", async c => Json(await c.ByTitle("100%")));
await Call("ByTitle '%'", async c => Json(await c.ByTitle("%")));
await Call("ByTitle 'a_b'", async c => Json(await c.ByTitle("a_b")));
await Call("ByTitle '_'", async c => Json(await c.ByTitle("_")));
await Call("ByTitle 'x\\'; DROP TABLE \"Entries\"; --'", async c => Json(await c.ByTitle("x'; DROP TABLE \"Entries\"; --")));
await Call("NotTitle None", async c => Json(await c.NotTitle(null)));
await Call("NotTitle ''", async c => Json(await c.NotTitle("")));
await Call("NotTitle 'apple'", async c => Json(await c.NotTitle("apple")));
await Call("NotTitle 'Apple'", async c => Json(await c.NotTitle("Apple")));
await Call("NotTitle 'APPLE'", async c => Json(await c.NotTitle("APPLE")));
await Call("NotTitle 'apple '", async c => Json(await c.NotTitle("apple ")));
await Call("NotTitle 'éclair'", async c => Json(await c.NotTitle("éclair")));
await Call("NotTitle 'Éclair'", async c => Json(await c.NotTitle("Éclair")));
await Call("NotTitle 'e\u0301clair'", async c => Json(await c.NotTitle("e\u0301clair")));
await Call("NotTitle 'हिन्दी'", async c => Json(await c.NotTitle("हिन्दी")));
await Call("NotTitle \"it's\"", async c => Json(await c.NotTitle("it's")));
await Call("NotTitle 'say \"hi\"'", async c => Json(await c.NotTitle("say \"hi\"")));
await Call("NotTitle '100%'", async c => Json(await c.NotTitle("100%")));
await Call("NotTitle '%'", async c => Json(await c.NotTitle("%")));
await Call("NotTitle 'a_b'", async c => Json(await c.NotTitle("a_b")));
await Call("NotTitle '_'", async c => Json(await c.NotTitle("_")));
await Call("NotTitle 'x\\'; DROP TABLE \"Entries\"; --'", async c => Json(await c.NotTitle("x'; DROP TABLE \"Entries\"; --")));
await Call("ByNote None", async c => Json(await c.ByNote(null)));
await Call("ByNote ''", async c => Json(await c.ByNote("")));
await Call("ByNote 'apple'", async c => Json(await c.ByNote("apple")));
await Call("ByNote 'Apple'", async c => Json(await c.ByNote("Apple")));
await Call("ByNote 'APPLE'", async c => Json(await c.ByNote("APPLE")));
await Call("ByNote 'apple '", async c => Json(await c.ByNote("apple ")));
await Call("ByNote 'éclair'", async c => Json(await c.ByNote("éclair")));
await Call("ByNote 'Éclair'", async c => Json(await c.ByNote("Éclair")));
await Call("ByNote 'e\u0301clair'", async c => Json(await c.ByNote("e\u0301clair")));
await Call("ByNote 'हिन्दी'", async c => Json(await c.ByNote("हिन्दी")));
await Call("ByNote \"it's\"", async c => Json(await c.ByNote("it's")));
await Call("ByNote 'say \"hi\"'", async c => Json(await c.ByNote("say \"hi\"")));
await Call("ByNote '100%'", async c => Json(await c.ByNote("100%")));
await Call("ByNote '%'", async c => Json(await c.ByNote("%")));
await Call("ByNote 'a_b'", async c => Json(await c.ByNote("a_b")));
await Call("ByNote '_'", async c => Json(await c.ByNote("_")));
await Call("ByNote 'x\\'; DROP TABLE \"Entries\"; --'", async c => Json(await c.ByNote("x'; DROP TABLE \"Entries\"; --")));
await Call("NotNote None", async c => Json(await c.NotNote(null)));
await Call("NotNote ''", async c => Json(await c.NotNote("")));
await Call("NotNote 'apple'", async c => Json(await c.NotNote("apple")));
await Call("NotNote 'Apple'", async c => Json(await c.NotNote("Apple")));
await Call("NotNote 'APPLE'", async c => Json(await c.NotNote("APPLE")));
await Call("NotNote 'apple '", async c => Json(await c.NotNote("apple ")));
await Call("NotNote 'éclair'", async c => Json(await c.NotNote("éclair")));
await Call("NotNote 'Éclair'", async c => Json(await c.NotNote("Éclair")));
await Call("NotNote 'e\u0301clair'", async c => Json(await c.NotNote("e\u0301clair")));
await Call("NotNote 'हिन्दी'", async c => Json(await c.NotNote("हिन्दी")));
await Call("NotNote \"it's\"", async c => Json(await c.NotNote("it's")));
await Call("NotNote 'say \"hi\"'", async c => Json(await c.NotNote("say \"hi\"")));
await Call("NotNote '100%'", async c => Json(await c.NotNote("100%")));
await Call("NotNote '%'", async c => Json(await c.NotNote("%")));
await Call("NotNote 'a_b'", async c => Json(await c.NotNote("a_b")));
await Call("NotNote '_'", async c => Json(await c.NotNote("_")));
await Call("NotNote 'x\\'; DROP TABLE \"Entries\"; --'", async c => Json(await c.NotNote("x'; DROP TABLE \"Entries\"; --")));
await Call("ByWord None", async c => Json(await c.ByWord(null)));
await Call("ByWord ''", async c => Json(await c.ByWord("")));
await Call("ByWord 'apple'", async c => Json(await c.ByWord("apple")));
await Call("ByWord 'Apple'", async c => Json(await c.ByWord("Apple")));
await Call("ByWord 'APPLE'", async c => Json(await c.ByWord("APPLE")));
await Call("ByWord 'apple '", async c => Json(await c.ByWord("apple ")));
await Call("ByWord 'éclair'", async c => Json(await c.ByWord("éclair")));
await Call("ByWord 'Éclair'", async c => Json(await c.ByWord("Éclair")));
await Call("ByWord 'e\u0301clair'", async c => Json(await c.ByWord("e\u0301clair")));
await Call("ByWord 'हिन्दी'", async c => Json(await c.ByWord("हिन्दी")));
await Call("ByWord \"it's\"", async c => Json(await c.ByWord("it's")));
await Call("ByWord 'say \"hi\"'", async c => Json(await c.ByWord("say \"hi\"")));
await Call("ByWord '100%'", async c => Json(await c.ByWord("100%")));
await Call("ByWord '%'", async c => Json(await c.ByWord("%")));
await Call("ByWord 'a_b'", async c => Json(await c.ByWord("a_b")));
await Call("ByWord '_'", async c => Json(await c.ByWord("_")));
await Call("ByWord 'x\\'; DROP TABLE \"Entries\"; --'", async c => Json(await c.ByWord("x'; DROP TABLE \"Entries\"; --")));
await Call("WithoutWord None", async c => Json(await c.WithoutWord(null)));
await Call("WithoutWord ''", async c => Json(await c.WithoutWord("")));
await Call("WithoutWord 'apple'", async c => Json(await c.WithoutWord("apple")));
await Call("WithoutWord 'Apple'", async c => Json(await c.WithoutWord("Apple")));
await Call("WithoutWord 'APPLE'", async c => Json(await c.WithoutWord("APPLE")));
await Call("WithoutWord 'apple '", async c => Json(await c.WithoutWord("apple ")));
await Call("WithoutWord 'éclair'", async c => Json(await c.WithoutWord("éclair")));
await Call("WithoutWord 'Éclair'", async c => Json(await c.WithoutWord("Éclair")));
await Call("WithoutWord 'e\u0301clair'", async c => Json(await c.WithoutWord("e\u0301clair")));
await Call("WithoutWord 'हिन्दी'", async c => Json(await c.WithoutWord("हिन्दी")));
await Call("WithoutWord \"it's\"", async c => Json(await c.WithoutWord("it's")));
await Call("WithoutWord 'say \"hi\"'", async c => Json(await c.WithoutWord("say \"hi\"")));
await Call("WithoutWord '100%'", async c => Json(await c.WithoutWord("100%")));
await Call("WithoutWord '%'", async c => Json(await c.WithoutWord("%")));
await Call("WithoutWord 'a_b'", async c => Json(await c.WithoutWord("a_b")));
await Call("WithoutWord '_'", async c => Json(await c.WithoutWord("_")));
await Call("WithoutWord 'x\\'; DROP TABLE \"Entries\"; --'", async c => Json(await c.WithoutWord("x'; DROP TABLE \"Entries\"; --")));
await Call("ByOwner None", async c => Json(await c.ByOwner(null)));
await Call("ByOwner ''", async c => Json(await c.ByOwner("")));
await Call("ByOwner 'apple'", async c => Json(await c.ByOwner("apple")));
await Call("ByOwner 'Apple'", async c => Json(await c.ByOwner("Apple")));
await Call("ByOwner 'APPLE'", async c => Json(await c.ByOwner("APPLE")));
await Call("ByOwner 'apple '", async c => Json(await c.ByOwner("apple ")));
await Call("ByOwner 'éclair'", async c => Json(await c.ByOwner("éclair")));
await Call("ByOwner 'Éclair'", async c => Json(await c.ByOwner("Éclair")));
await Call("ByOwner 'e\u0301clair'", async c => Json(await c.ByOwner("e\u0301clair")));
await Call("ByOwner 'हिन्दी'", async c => Json(await c.ByOwner("हिन्दी")));
await Call("ByOwner \"it's\"", async c => Json(await c.ByOwner("it's")));
await Call("ByOwner 'say \"hi\"'", async c => Json(await c.ByOwner("say \"hi\"")));
await Call("ByOwner '100%'", async c => Json(await c.ByOwner("100%")));
await Call("ByOwner '%'", async c => Json(await c.ByOwner("%")));
await Call("ByOwner 'a_b'", async c => Json(await c.ByOwner("a_b")));
await Call("ByOwner '_'", async c => Json(await c.ByOwner("_")));
await Call("ByOwner 'x\\'; DROP TABLE \"Entries\"; --'", async c => Json(await c.ByOwner("x'; DROP TABLE \"Entries\"; --")));
await Call("anywhere None", async c => Json(await c.AnyWordAnywhere(null)));
await Call("anywhere 'red'", async c => Json(await c.AnyWordAnywhere("red")));
await Call("anywhere 'RED'", async c => Json(await c.AnyWordAnywhere("RED")));
await Call("anywhere 'nothing'", async c => Json(await c.AnyWordAnywhere("nothing")));
await Call("mixed None 2", async c => Json(await c.Mixed(null, 2)));
await Call("mixed 'a' 4", async c => Json(await c.Mixed("a", 4)));
await Call("mixed '' 0", async c => Json(await c.Mixed("", 0)));
await Call("ownerLikes", async c => Json(await c.OwnerLikes(0)));
await Call("shape (0, 0, 0, 0)", async c => Json(await c.Shape(false, false, false, false)));
await Call("shape (1, 0, 0, 0)", async c => Json(await c.Shape(true, false, false, false)));
await Call("shape (0, 1, 0, 0)", async c => Json(await c.Shape(false, true, false, false)));
await Call("shape (0, 0, 1, 0)", async c => Json(await c.Shape(false, false, true, false)));
await Call("shape (0, 0, 0, 1)", async c => Json(await c.Shape(false, false, false, true)));
await Call("shape (1, 0, 1, 0)", async c => Json(await c.Shape(true, false, true, false)));
await Call("shape (0, 1, 0, 1)", async c => Json(await c.Shape(false, true, false, true)));
await Call("shape (1, 1, 0, 0)", async c => Json(await c.Shape(true, true, false, false)));
await Call("bothWords None None", async c => Json(await c.BothWords(null, null)));
await Call("eitherWord None None", async c => Json(await c.EitherWord(null, null)));
await Call("two None None", async c => Json(await c.Two(null, null)));
await Call("bothWords red None", async c => Json(await c.BothWords("red", null)));
await Call("eitherWord red None", async c => Json(await c.EitherWord("red", null)));
await Call("two red None", async c => Json(await c.Two("red", null)));
await Call("bothWords red blue", async c => Json(await c.BothWords("red", "blue")));
await Call("eitherWord red blue", async c => Json(await c.EitherWord("red", "blue")));
await Call("two red blue", async c => Json(await c.Two("red", "amit")));
await Call("bothWords red red", async c => Json(await c.BothWords("red", "red")));
await Call("eitherWord red red", async c => Json(await c.EitherWord("red", "red")));
await Call("two red red", async c => Json(await c.Two("red", "Zoë")));
await Call("bothWords red nothing", async c => Json(await c.BothWords("red", "nothing")));
await Call("eitherWord red nothing", async c => Json(await c.EitherWord("red", "nothing")));
await Call("two red nothing", async c => Json(await c.Two("red", "nothing")));
await Call("LookupOwner None None", async c => Json(await c.LookupOwner(null, null)));
await Call("LookupOwner '' 5", async c => Json(await c.LookupOwner("", 5)));
await Call("LookupOwner 'amit' None", async c => Json(await c.LookupOwner("amit", null)));
await Call("LookupOwner 'amit' 5", async c => Json(await c.LookupOwner("amit", 5)));
await Call("LookupOwner 'red' None", async c => Json(await c.LookupOwner("red", null)));
await Call("LookupOwner 'nobody' None", async c => Json(await c.LookupOwner("nobody", null)));
await Call("LookupOwner 'AMIT' None", async c => Json(await c.LookupOwner("AMIT", null)));
await Call("LookupOwner '%' None", async c => Json(await c.LookupOwner("%", null)));
await Call("LookupOwner 'हिन्दी' None", async c => Json(await c.LookupOwner("हिन्दी", null)));
await Call("LookupTracked None None", async c => Json(await c.LookupTracked(null, null)));
await Call("LookupTracked '' 5", async c => Json(await c.LookupTracked("", 5)));
await Call("LookupTracked 'amit' None", async c => Json(await c.LookupTracked("amit", null)));
await Call("LookupTracked 'amit' 5", async c => Json(await c.LookupTracked("amit", 5)));
await Call("LookupTracked 'red' None", async c => Json(await c.LookupTracked("red", null)));
await Call("LookupTracked 'nobody' None", async c => Json(await c.LookupTracked("nobody", null)));
await Call("LookupTracked 'AMIT' None", async c => Json(await c.LookupTracked("AMIT", null)));
await Call("LookupTracked '%' None", async c => Json(await c.LookupTracked("%", null)));
await Call("LookupTracked 'हिन्दी' None", async c => Json(await c.LookupTracked("हिन्दी", null)));
await Call("LookupWord None None", async c => Json(await c.LookupWord(null, null)));
await Call("LookupWord '' 5", async c => Json(await c.LookupWord("", 5)));
await Call("LookupWord 'amit' None", async c => Json(await c.LookupWord("amit", null)));
await Call("LookupWord 'amit' 5", async c => Json(await c.LookupWord("amit", 5)));
await Call("LookupWord 'red' None", async c => Json(await c.LookupWord("red", null)));
await Call("LookupWord 'nobody' None", async c => Json(await c.LookupWord("nobody", null)));
await Call("LookupWord 'AMIT' None", async c => Json(await c.LookupWord("AMIT", null)));
await Call("LookupWord '%' None", async c => Json(await c.LookupWord("%", null)));
await Call("LookupWord 'हिन्दी' None", async c => Json(await c.LookupWord("हिन्दी", null)));
await Call("paged None None", async c => Json(await c.Paged(null, null)));
await Call("paged 0 3", async c => Json(await c.Paged(0, 3)));
await Call("paged 2 2", async c => Json(await c.Paged(2, 2)));
await Call("paged 8 5", async c => Json(await c.Paged(8, 5)));
await Call("paged 100 5", async c => Json(await c.Paged(100, 5)));
await Call("paged 0 0", async c => Json(await c.Paged(0, 0)));
await Call("paged None 0", async c => Json(await c.Paged(null, 0)));
await Call("paged -1 3", async c => Json(await c.Paged(-1, 3)));
await Call("paged 0 -1", async c => Json(await c.Paged(0, -1)));
await Call("paged -1 -1", async c => Json(await c.Paged(-1, -1)));
await Call("paged 2147483647 1", async c => Json(await c.Paged(2147483647, 1)));
await Call("paged 0 2147483647", async c => Json(await c.Paged(0, 2147483647)));
await Call("skipOnly 0", async c => Json(await c.SkipOnly(0)));
await Call("skipOnly 3", async c => Json(await c.SkipOnly(3)));
await Call("skipOnly 100", async c => Json(await c.SkipOnly(100)));
await Call("skipOnly -1", async c => Json(await c.SkipOnly(-1)));
await Call("takeOnly 0", async c => Json(await c.TakeOnly(0)));
await Call("takeOnly 3", async c => Json(await c.TakeOnly(3)));
await Call("takeOnly 100", async c => Json(await c.TakeOnly(100)));
await Call("takeOnly -1", async c => Json(await c.TakeOnly(-1)));
await Call("fullPaged 0 3 1", async c => Json(await c.FullPaged(0, 3, 1)));
await Call("fullPaged 3 3 None", async c => Json(await c.FullPaged(3, 3, null)));
await Call("fullPaged 0 0 1", async c => Json(await c.FullPaged(0, 0, 1)));
await Call("fullPaged 50 3 1", async c => Json(await c.FullPaged(50, 3, 1)));
await Call("fullPaged -1 3 1", async c => Json(await c.FullPaged(-1, 3, 1)));
await Call("fullPaged 0 -1 1", async c => Json(await c.FullPaged(0, -1, 1)));
await Call("ties 0 3", async c => Json(await c.Ties(0, 3)));
await Call("noteOrder 0 3", async c => Json(await c.NoteOrder(0, 3)));
await Call("ties 1 3", async c => Json(await c.Ties(1, 3)));
await Call("noteOrder 1 3", async c => Json(await c.NoteOrder(1, 3)));
await Call("ties 3 3", async c => Json(await c.Ties(3, 3)));
await Call("noteOrder 3 3", async c => Json(await c.NoteOrder(3, 3)));
await Call("ties 0 20", async c => Json(await c.Ties(0, 20)));
await Call("noteOrder 0 20", async c => Json(await c.NoteOrder(0, 20)));
await Call("titleOrder", async c => Json(await c.TitleOrder()));
await Call("rankOnly", async c => Json(await c.RankOnly()));
await Call("unordered 0 3", async c => Json(await c.Unordered(0, 3)));
await Call("unordered 2 2", async c => Json(await c.Unordered(2, 2)));
await Call("bang amit", async c => Json(await c.BangOwner("amit")));
await Call("emptyDefault", async c => Json(await c.EmptyByDefault(null)));
await Call("holds %", async c => Json(await c.Holds("%")));
await Call("holds _", async c => Json(await c.Holds("_")));
await Call("starts a", async c => Json(await c.Starts("a")));
await Call("ownerNot", async c => Json(await c.OwnerNot("amit")));
await Call("entities", async c => Json(await c.Entities("apple")));
await Call("looped", async c => Json(await c.Looped(new List<string> { "red", "blue" })));
await Call("reassigned", async c => Json(await c.Reassigned(3)));
await Call("bumped", async c => Json(await c.Bumped(3)));
await Call("anyBuilt", async c => Json(await c.AnyBuilt("apple")));
await Call("countPaged", async c => Json(await c.CountPaged(2)));

/// SQL Server has no server here: the connection is never opened, each statement
/// is written down and answered with no row (a count with 0, a lookup with one).
class Closed : DbConnectionInterceptor
{
    public override ValueTask<InterceptionResult> ConnectionOpeningAsync(DbConnection c, ConnectionEventData d, InterceptionResult r, CancellationToken t = default) =>
        ValueTask.FromResult(InterceptionResult.Suppress());
}

class Capture : DbCommandInterceptor
{
    public string Label = "";

    public override ValueTask<InterceptionResult<DbDataReader>> ReaderExecutingAsync(DbCommand command, CommandEventData d, InterceptionResult<DbDataReader> r, CancellationToken t = default)
    {
        var values = string.Join(", ", command.Parameters.Cast<DbParameter>().Select(p => $"{p.ParameterName}={p.Value}"));
        Console.WriteLine($"-- {Label} [{values}]\n{command.CommandText}");
        var table = new DataTable();
        var sql = command.CommandText;
        if (sql.StartsWith("SELECT COUNT(*)"))
        {
            table.Columns.Add("c", typeof(int));
            table.Rows.Add(0);
        }
        else if (sql.StartsWith("SELECT TOP(1) [p].[PersonId]"))
        {
            table.Columns.Add("PersonId", typeof(int));
            table.Columns.Add("Bio", typeof(string));
            table.Columns.Add("Name", typeof(string));
            table.Rows.Add(1, "a", "amit");
        }
        else if (sql.StartsWith("SELECT TOP(1) [m].[EntryId]"))
        {
            table.Columns.Add("EntryId", typeof(int));
            table.Columns.Add("Word", typeof(string));
            table.Rows.Add(1, "red");
        }
        return ValueTask.FromResult(InterceptionResult<DbDataReader>.SuppressWithResult(table.CreateDataReader()));
    }
}
