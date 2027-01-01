using System.Globalization;
using Microsoft.EntityFrameworkCore;

public static partial class Cases
{
    static List<T> All<T>(Run r) where T : class => r.Db.Set<T>().ToList();
    static T One<T>(Run r, params object[] key) where T : class => r.Db.Set<T>().Find(key);
    static Action<Db> Manuals => db => { foreach (var i in new[] { 2, 3, 5, 9 }) db.Add(new Manual { Id = i, Name = "m" + i }); };
    static Action<Db> Slots => db => { db.Add(new Slot { Position = 1, Name = "a" }); db.SaveChanges(); db.Add(new Slot { Position = 2, Name = "b" }); db.SaveChanges(); db.Add(new Slot { Position = 3, Name = "c" }); };
    static Action<Db> Tree => db =>
    {
        db.Add(new Node { Name = "root" }); db.SaveChanges();
        db.Add(new Node { Name = "kid1", ParentId = 1 }); db.SaveChanges();
        db.Add(new Node { Name = "kid2", ParentId = 1 }); db.SaveChanges();
        db.Add(new Node { Name = "grandkid", ParentId = 2 });
    };
    static Action<Db> TeamWithCaptain => db =>
    {
        var t = new Team { Name = "t", Players = [new Player { Name = "p1" }, new Player { Name = "p2" }] };
        db.Add(t); db.SaveChanges();
        t.Captain = t.Players.Single(p => p.Name == "p1");
    };

    static IEnumerable<Case> Changes()
    {
        Case C(string name, string what, Action<Db> seed, Action<Run> act) => new("chg-" + name, what, seed, act);

        yield return C("updates-by-key", "Read rows one by one as 9, 2, 5, 3 and change each in that order.", Manuals, r =>
        {
            foreach (var id in new[] { 9, 2, 5, 3 }) One<Manual>(r, id).Name += "!";
            r.Save();
        });
        yield return C("deletes-by-key", "Read and Remove rows as 9, 2, 5, 3.", Manuals, r =>
        {
            foreach (var id in new[] { 9, 2, 5, 3 }) r.Db.Remove(One<Manual>(r, id));
            r.Save();
        });
        yield return C("mixed-one-table", "Add 7, change 9, delete 5, add 1, change 3, delete 2 (one table).", Manuals, r =>
        {
            var rows = All<Manual>(r).ToDictionary(x => x.Id);
            r.Db.Add(new Manual { Id = 7, Name = "new7" });
            rows[9].Name = "up9";
            r.Db.Remove(rows[5]);
            r.Db.Add(new Manual { Id = 1, Name = "new1" });
            rows[3].Name = "up3";
            r.Db.Remove(rows[2]);
            r.Save();
        });
        // A table with both deletes and inserts: EF holds the delete that was Removed last back one level.
        Action<Run> Mix(int[] removes, int[] updates, int[] adds) => r =>
        {
            var rows = All<Manual>(r).ToDictionary(x => x.Id);
            foreach (var id in removes) r.Db.Remove(rows[id]);
            foreach (var id in updates) rows[id].Name = "up" + id;
            foreach (var id in adds) r.Db.Add(new Manual { Id = id, Name = "new" + id });
            r.Save();
        };
        yield return C("delete-update-insert-remove-2-then-5", "Remove 2 then 5, change 9 and 3, add 7 and 1.", Manuals, Mix([2, 5], [9, 3], [7, 1]));
        yield return C("delete-update-no-insert", "Remove 5 then 2, change 9 and 3, no insert: plain Deleted-before-Modified.", Manuals, Mix([5, 2], [9, 3], []));
        yield return C("three-deletes-one-insert", "Remove 9, 2, 5 (in that order), change 3, add 1.", Manuals, Mix([9, 2, 5], [3], [1]));
        yield return C("three-deletes-last-is-smallest", "Remove 9, 5, 2 (in that order), change 3, add 1.", Manuals, Mix([9, 5, 2], [3], [1]));
        yield return C("delete-insert-other-tables", "Table Apple has a delete and an insert; unrelated inserts into Cherry and banana and an update in Cherry. The Apple insert goes to a later level.",
            db => { db.Add(new Beta { Name = "b" }); db.Add(new Gamma { Name = "g" }); }, r =>
        {
            r.Db.Add(new Gamma { Name = "g2" });
            r.Db.Add(new Beta { Name = "b2" });
            r.Db.Add(new Alpha { Name = "a" });
            r.Db.Remove(One<Gamma>(r, 1));
            One<Beta>(r, 1).Name = "up";
            r.Save();
        });
        Action<Db> three = db => { db.Add(new Alpha { Name = "a" }); db.Add(new Beta { Name = "b" }); db.Add(new Gamma { Name = "g" }); };
        yield return C("mixed-tables-1", "Insert into Apple, update Cherry, delete from banana (unrelated tables).", three, r =>
        {
            r.Db.Remove(One<Alpha>(r, 1));
            One<Beta>(r, 1).Name = "b2";
            r.Db.Add(new Gamma { Name = "g2" });
            r.Save();
        });
        yield return C("mixed-tables-2", "Delete from Apple, update Cherry, insert into banana: table name or state first?", three, r =>
        {
            r.Db.Add(new Alpha { Name = "a2" });
            One<Beta>(r, 1).Name = "b2";
            r.Db.Remove(One<Gamma>(r, 1));
            r.Save();
        });
        yield return C("update-columns", "Only changed columns are written; column order in SET; a value set back to the old one is not written.",
            db => db.Add(new Item { Name = "i", Stock = 5, Version = 1 }), r =>
        {
            var i = One<Item>(r, 1);
            i.Version = 2; i.Stock = 6; i.Name = "other"; i.Name = "i";
            r.Save();
        });
        yield return C("delete-add-same-key-new-object", "Remove row 3 and Add a new object with key 3 (and a new name).", Manuals, r =>
        {
            r.Db.Remove(One<Manual>(r, 3));
            r.Db.Add(new Manual { Id = 3, Name = "again" });
            r.Tracker("tracker before SaveChanges");
            r.Save();
        });
        yield return C("delete-add-same-key-equal-values", "Remove row 3 and Add a new object with the same key and the same values.", Manuals, r =>
        {
            r.Db.Remove(One<Manual>(r, 3));
            r.Db.Add(new Manual { Id = 3, Name = "m3" });
            r.Save();
        });
        yield return C("delete-add-same-object", "Remove row 3 and Add the same object again (name changed).", Manuals, r =>
        {
            var m = One<Manual>(r, 3);
            r.Db.Remove(m); m.Name = "again"; r.Db.Add(m);
            r.Tracker("tracker before SaveChanges");
            r.Save();
        });
        yield return C("unique-swap", "Swap the unique Position of two rows.", Slots, r =>
        {
            var s = All<Slot>(r).OrderBy(x => x.Id).ToList();
            (s[0].Position, s[1].Position) = (2, 1);
            r.Save();
        });
        yield return C("unique-chain", "Row 1 takes position 2, row 2 moves to 4: row 2 must be written first although its key is larger.", Slots, r =>
        {
            var s = All<Slot>(r).OrderBy(x => x.Id).ToList();
            s[0].Position = 2; s[1].Position = 4;
            r.Save();
        });
        yield return C("unique-delete-then-take", "Delete row 3 and give its position to row 1 and a new row takes row 1's old position.", Slots, r =>
        {
            var s = All<Slot>(r).OrderBy(x => x.Id).ToList();
            r.Db.Add(new Slot { Position = 1, Name = "new" });
            s[0].Position = 3;
            r.Db.Remove(s[2]);
            r.Save();
        });
        yield return C("self-insert-child-first", "New tree added leaf first, linked by navigation.", null, r =>
        {
            var root = new Node { Name = "root" };
            var mid = new Node { Name = "mid", Parent = root };
            r.Db.Add(new Node { Name = "leaf", Parent = mid });
            r.Db.Add(new Node { Name = "other-root" });
            r.Save();
        });
        yield return C("self-delete-tree", "All nodes loaded and removed, root first.", Tree, r =>
        {
            foreach (var n in r.Db.Set<Node>().AsEnumerable().OrderBy(x => x.Id).ToList()) r.Db.Remove(n);
            r.Save();
        });
        yield return C("self-delete-root-only", "All nodes loaded, only root removed (optional self FK, ClientSetNull).", Tree, r =>
        {
            var rows = r.Db.Set<Node>().AsEnumerable().OrderBy(x => x.Id).ToList();
            r.Db.Remove(rows[0]);
            r.Save();
        });
        yield return C("self-cycle-insert", "Two new nodes that are each other's parent.", null, r =>
        {
            var a = new Node { Name = "a" }; var b = new Node { Name = "b", Parent = a };
            a.Parent = b;
            r.Db.Add(a);
            r.Save();
        });
        yield return C("two-tables-new-cycle", "New team whose captain is a new player of that team.", null, r =>
        {
            var p = new Player { Name = "p" };
            var t = new Team { Name = "t", Players = [p], Captain = p };
            r.Db.Add(t);
            r.Save();
        });
        yield return C("two-tables-new-no-cycle", "New team with players, one other new team whose captain is a player of the first.", null, r =>
        {
            var p = new Player { Name = "p" };
            var t1 = new Team { Name = "t1", Players = [p] };
            r.Db.Add(new Team { Name = "t2", Captain = p });
            r.Db.Add(t1);
            r.Save();
        });
        yield return C("two-tables-delete-cycle", "Team, players and captain link loaded; Remove(team).", TeamWithCaptain, r =>
        {
            var t = r.Db.Set<Team>().Include(x => x.Players).Single();
            r.Db.Remove(t);
            r.Tracker("tracker after Remove, before SaveChanges");
            r.Save();
        });
        yield return C("two-tables-delete-captain", "Remove the player who is captain (team loaded, optional FK).", TeamWithCaptain, r =>
        {
            var t = r.Db.Set<Team>().Include(x => x.Players).Single();
            r.Db.Remove(t.Players.Single(p => p.Name == "p1"));
            r.Save();
        });
        yield return new("ins-string-keys-culture-da", "CurrentCulture da-DK (where 'aa' sorts after 'z'): string keys added as b, aa, z.", null, r =>
        {
            CultureInfo.CurrentCulture = CultureInfo.GetCultureInfo("da-DK");
            try
            {
                foreach (var id in new[] { "b", "aa", "z" }) r.Db.Add(new Code { Id = id, Name = "n" });
                r.Save();
            }
            finally { CultureInfo.CurrentCulture = CultureInfo.InvariantCulture; }
        });
    }
}
