using Microsoft.EntityFrameworkCore;

public static partial class Cases
{
    static IEnumerable<Case> Saves()
    {
        Case C(string name, string what, Action<Db> seed, Action<Run> act) => new("save-" + name, what, seed, act);

        yield return C("twice", "Add, save; change the same object and add another, save.", null, r =>
        {
            var a = new Alpha { Name = "one" };
            r.Db.Add(a); r.Save("first SaveChanges");
            a.Name = "one-changed"; r.Db.Add(new Alpha { Name = "two" }); r.Save("second SaveChanges");
        });
        yield return C("delete-then-again", "Remove, save, save again.", Manuals, r =>
        {
            r.Db.Remove(One<Manual>(r, 3)); r.Save("first SaveChanges"); r.Save("second SaveChanges");
        });
        yield return C("nothing", "Rows read, one value set to itself: no transaction, no statement, returns 0.", Manuals, r =>
        {
            var m = One<Manual>(r, 3); m.Name = "m3";
            r.Save();
        });
        yield return C("unique-half-way", "Three new slots, the second repeats a stored position. Then fix it and save again.", Slots, r =>
        {
            var bad = new Slot { Position = 1, Name = "bad" };
            r.Db.AddRange(new Slot { Position = 10, Name = "ok1" }, bad, new Slot { Position = 11, Name = "ok2" });
            r.Save("first SaveChanges");
            bad.Position = 12;
            r.Save("second SaveChanges");
        });
        yield return C("update-then-failing-insert", "A change, a delete and a failing insert; nothing may stay. Then drop the bad row and save again.", Slots, r =>
        {
            var s = All<Slot>(r).OrderBy(x => x.Id).ToList();
            s[0].Name = "changed";
            r.Db.Remove(s[1]);
            var bad = new Slot { Position = 3, Name = "bad" };
            r.Db.Add(bad);
            r.Save("first SaveChanges");
            r.Db.Remove(bad);
            r.Save("second SaveChanges");
        });
        yield return C("same-again-after-failure", "Save the same failing set twice.", Slots, r =>
        {
            r.Db.Add(new Slot { Position = 1, Name = "bad" });
            r.Save("first SaveChanges");
            r.Save("second SaveChanges");
        });
        yield return C("foreign-key-half-way", "A new author with a book, plus a book for an author that does not exist.", null, r =>
        {
            r.Db.Add(new Author { Name = "a", Books = [new Book { Title = "good" }] });
            var bad = new Book { Title = "bad", AuthorId = 99 };
            r.Db.Add(bad);
            r.Save("first SaveChanges");
            r.Db.Remove(bad);
            r.Save("second SaveChanges");
        });
        yield return C("inside-own-transaction", "BeginTransaction; a good save, a failing save, Commit.", Slots, r =>
        {
            using var tx = r.Db.Database.BeginTransaction();
            r.Note("transaction begun by the case");
            r.Db.Add(new Slot { Position = 10, Name = "kept" });
            r.Save("first SaveChanges");
            var bad = new Slot { Position = 1, Name = "bad" };
            r.Db.Add(bad);
            r.Save("second SaveChanges");
            tx.Commit();
            r.Note("committed by the case");
        });
        yield return C("own-transaction-rolled-back", "A good save inside a transaction that is then rolled back: the tracker still holds the row as saved.", null, r =>
        {
            using (var tx = r.Db.Database.BeginTransaction())
            {
                r.Db.Add(new Alpha { Name = "gone" });
                r.Save("first SaveChanges");
                tx.Rollback();
            }
            r.Save("second SaveChanges");
        });
    }

    static IEnumerable<Case> Concurrency()
    {
        Case C(string name, string what, Action<Run> act) => new("con-" + name, what, db =>
        {
            db.Add(new Plain { Name = "p1", Stock = 1 }); db.SaveChanges(); db.Add(new Plain { Name = "p2", Stock = 1 }); db.SaveChanges();
            db.Add(new Item { Name = "i1", Stock = 1, Version = 1 }); db.SaveChanges(); db.Add(new Item { Name = "i2", Stock = 1, Version = 1 });
        }, act);
        void Gone<T>(Run r, int id) where T : class => r.Other(db => db.Remove(db.Set<T>().Find(id)));

        yield return C("update-row-gone", "Change a row someone else deleted. Then save again.", r =>
        {
            var p = One<Plain>(r, 1); Gone<Plain>(r, 1);
            p.Name = "mine";
            r.Save("first SaveChanges");
            r.Save("second SaveChanges");
        });
        yield return C("delete-row-gone", "Remove a row someone else deleted.", r =>
        {
            var p = One<Plain>(r, 1); Gone<Plain>(r, 1);
            r.Db.Remove(p);
            r.Save();
        });
        yield return C("second-of-three-gone", "Three writes, the middle row is gone: which statements are sent, what stays.", r =>
        {
            var p1 = One<Plain>(r, 1); var p2 = One<Plain>(r, 2); Gone<Plain>(r, 2);
            p1.Name = "mine1"; p2.Name = "mine2";
            r.Db.Add(new Plain { Name = "new", Stock = 3 });
            r.Save();
        });
        yield return C("plain-changed", "No token: someone else changed another column; only my column is written.", r =>
        {
            var p = One<Plain>(r, 1);
            r.Other(db => db.Set<Plain>().Find(1).Stock = 7);
            p.Name = "mine";
            r.Save();
        });
        yield return C("token-changed", "Token Version: someone else raised it before my update.", r =>
        {
            var i = One<Item>(r, 1);
            r.Other(db => db.Set<Item>().Find(1).Version = 2);
            i.Name = "mine";
            r.Save("first SaveChanges");
            r.Save("second SaveChanges");
        });
        yield return C("token-delete-changed", "Token Version: someone else raised it before my delete.", r =>
        {
            var i = One<Item>(r, 1);
            r.Other(db => db.Set<Item>().Find(1).Version = 2);
            r.Db.Remove(i);
            r.Save();
        });
        yield return C("token-ok", "Token checked with the old value, new value written.", r =>
        {
            var i = One<Item>(r, 1);
            i.Stock = 2; i.Version = 2;
            r.Save();
        });
        yield return C("cascade-child-gone", "Remove a parent whose loaded child someone else already deleted.", r =>
        {
            r.Db.Add(new Author { Name = "a", Books = [new Book { Title = "b" }] }); r.Db.SaveChanges();
            var a = r.Db.Set<Author>().Include(x => x.Books).Single();
            Gone<Book>(r, 1);
            r.Db.Remove(a);
            r.Save();
        });
    }
}
