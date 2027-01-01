public static partial class Cases
{
    static Guid G(int n) => Guid.Parse($"{n:x8}-0000-0000-0000-000000000000");

    static IEnumerable<Case> Inserts()
    {
        Case C(string name, string what, Action<Run> act, Action<Db> seed = null) => new("ins-" + name, what, seed, act);

        yield return C("one-type", "Add c, a, b (generated int keys). Returned keys follow the statement order.", r =>
        {
            foreach (var n in new[] { "c", "a", "b" }) r.Db.Add(new Alpha { Name = n });
            r.Save();
        });
        yield return C("addrange-remove-readd", "Add x, y, z; detach x (Remove of an Added row); Add x again. Is the order by first add or by last add?", r =>
        {
            var x = new Alpha { Name = "x" };
            r.Db.AddRange(x, new Alpha { Name = "y" }, new Alpha { Name = "z" });
            r.Db.Remove(x);
            r.Db.Add(x);
            r.Save();
        });
        yield return C("three-unrelated", "Add Alpha, Beta, Gamma, Alpha, Beta, Gamma (tables banana, Cherry, Apple).", r =>
        {
            for (var i = 1; i <= 2; i++) r.Db.AddRange(new Alpha { Name = "a" + i }, new Beta { Name = "b" + i }, new Gamma { Name = "g" + i });
            r.Save();
        });
        yield return C("three-unrelated-reversed", "The same rows added as Gamma, Beta, Alpha.", r =>
        {
            for (var i = 1; i <= 2; i++) r.Db.AddRange(new Gamma { Name = "g" + i }, new Beta { Name = "b" + i }, new Alpha { Name = "a" + i });
            r.Save();
        });
        yield return C("child-added-first", "Add two books before their authors, linked by navigation. Book of the second author added first.", r =>
        {
            var a1 = new Author { Name = "a1" }; var a2 = new Author { Name = "a2" };
            r.Db.Add(new Book { Title = "of-a2", Author = a2 });
            r.Db.Add(new Book { Title = "of-a1", Author = a1 });
            r.Db.Add(a1); r.Db.Add(a2);
            r.Save();
        });
        yield return C("graph-by-parent", "Add two authors, each with two books in the collection; one Add call per author.", r =>
        {
            r.Db.Add(new Author { Name = "a1", Books = [new Book { Title = "b1" }, new Book { Title = "b2" }] });
            r.Db.Add(new Author { Name = "a2", Books = [new Book { Title = "b3" }, new Book { Title = "b4" }] });
            r.Save();
        });
        yield return C("chain-and-unrelated", "Add Gamma (table Apple), then Book with new Author, then Alpha (table banana). Shows dependency levels against table names.", r =>
        {
            r.Db.Add(new Gamma { Name = "g" });
            r.Db.Add(new Book { Title = "t", Author = new Author { Name = "a" } });
            r.Db.Add(new Alpha { Name = "z" });
            r.Save();
        });
        yield return C("new-child-of-old-parent", "New books for a stored author and for a new author; new-author book added first.", r =>
        {
            r.Db.Add(new Book { Title = "for-new", Author = new Author { Name = "new" } });
            r.Db.Add(new Book { Title = "for-old", AuthorId = 1 });
            r.Save();
        }, db => db.Add(new Author { Name = "old" }));
        yield return C("explicit-keys", "Manual keys added as 3, 1, 20, 2.", r =>
        {
            foreach (var id in new[] { 3, 1, 20, 2 }) r.Db.Add(new Manual { Id = id, Name = "m" + id });
            r.Save();
        });
        yield return C("explicit-on-generated", "Generated-key type with keys set by the app (30, 10) mixed with unset ones.", r =>
        {
            r.Db.Add(new Alpha { Id = 30, Name = "set30" });
            r.Db.Add(new Alpha { Name = "gen1" });
            r.Db.Add(new Alpha { Id = 10, Name = "set10" });
            r.Db.Add(new Alpha { Name = "gen2" });
            r.Save();
        });
        yield return C("string-keys", "String keys added as b, A, a, B, _x, a10, a9.", r =>
        {
            foreach (var id in new[] { "b", "A", "a", "B", "_x", "a10", "a9" }) r.Db.Add(new Code { Id = id, Name = "n" });
            r.Save();
        });
        yield return C("guid-keys-set", "GUID keys set by the app, added as 3, 1, 2 (first four bytes differ).", r =>
        {
            foreach (var n in new[] { 3, 1, 2 }) r.Db.Add(new Token { Id = G(n), Name = "t" + n });
            r.Save();
        });
        yield return C("guid-key-generated-one", "One row with an unset GUID key: the value is made in the app and sent, nothing is read back.", r =>
        {
            var t = new Token { Name = "t" };
            r.Db.Add(t);
            r.Note($"key set at Add: {t.Id != Guid.Empty}");
            r.Save();
        });
        yield return C("guid-keys-generated-many", "Eight rows with unset GUID keys. Only the facts about the order are recorded, the keys differ per run.", r =>
        {
            var rows = Enumerable.Range(1, 8).Select(i => new Token { Name = "t" + i }).ToList();
            foreach (var t in rows) r.Db.Add(t);
            var sent = r.SaveQuiet().Where(v => v is string s && s.Length == 2 && s[0] == 't').Cast<string>().ToList();
            var byName = rows.ToDictionary(t => t.Name, t => t.Id);
            r.Note($"order sent equals add order: {sent.SequenceEqual(rows.Select(t => t.Name))}");
            r.Note($"order sent equals ascending .NET Guid order of the keys: {sent.SequenceEqual(rows.OrderBy(t => t.Id).Select(t => t.Name))}");
        });
        yield return C("composite-keys", "Seat(Hall, Num) added as (b,1), (a,10), (a,2), (B,1).", r =>
        {
            foreach (var (h, n) in new[] { ("b", 1), ("a", 10), ("a", 2), ("B", 1) }) r.Db.Add(new Seat { Hall = h, Num = n, Name = "s" });
            r.Save();
        });
    }
}
