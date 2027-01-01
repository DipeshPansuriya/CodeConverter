using Microsoft.EntityFrameworkCore;

public static partial class Cases
{
    // Folder 1: two docs (two pages each), two memos, notes, clips, pins, stubs. Folder 2: one of each.
    static Folder FolderWith<T>(string name, Func<Folder, List<T>> list, params T[] rows)
    {
        var f = new Folder { Name = name }; list(f).AddRange(rows); return f;
    }
    static Action<Db> Docs => db =>
    {
        db.Add(new Folder { Name = "f1", Docs = [
            new Doc { Name = "d1", Pages = [new Page { Name = "p1" }, new Page { Name = "p2" }] },
            new Doc { Name = "d2", Pages = [new Page { Name = "p3" }, new Page { Name = "p4" }] }] });
        db.SaveChanges();
        db.Add(new Folder { Name = "f2", Docs = [new Doc { Name = "d3" }] });
    };
    static Action<Db> Kids<T>(Func<Folder, List<T>> list) where T : class, new() => db =>
    {
        var f = new Folder { Name = "f1" }; list(f).AddRange([new T(), new T(), new T()]);
        var i = 0; foreach (var x in list(f)) ((dynamic)x).Name = "k" + ++i;
        db.Add(f);
    };

    static IEnumerable<Case> Cascade()
    {
        Case C(string name, string what, Action<Db> seed, Action<Run> act) => new("cas-" + name, what, seed, act);
        Folder F(Run r, int id = 1) => r.Db.Set<Folder>().Single(f => f.Id == id);
        List<T> Load<T>(Run r) where T : class => r.Db.Set<T>().AsEnumerable().ToList();

        yield return C("required-all-loaded", "Folder, its docs and pages loaded; Remove(folder). Order of the deletes.", Docs, r =>
        {
            var f = r.Db.Set<Folder>().Include(x => x.Docs).ThenInclude(d => d.Pages).Single(x => x.Id == 1);
            r.Db.Remove(f);
            r.Tracker("tracker after Remove, before SaveChanges");
            r.Save();
        });
        yield return C("required-loaded-backwards", "The same, but pages and docs are read first and in descending key order.", Docs, r =>
        {
            _ = r.Db.Set<Page>().OrderByDescending(x => x.Id).ToList();
            _ = r.Db.Set<Doc>().Where(x => x.FolderId == 1).OrderByDescending(x => x.Id).ToList();
            r.Db.Remove(F(r));
            r.Save();
        });
        yield return C("required-not-loaded", "Only the folder loaded; Remove(folder). One DELETE, the database cascades.", Docs, r =>
        {
            r.Db.Remove(F(r));
            r.Save();
        });
        yield return C("required-partly-loaded", "Folder, doc 2 and page 1 loaded (page 1 belongs to doc 1, which is not loaded).", Docs, r =>
        {
            var f = F(r);
            _ = r.Db.Set<Doc>().Single(x => x.Id == 2);
            _ = r.Db.Set<Page>().Single(x => x.Id == 1);
            r.Db.Remove(f);
            r.Tracker("tracker after Remove, before SaveChanges");
            r.Save();
        });
        yield return C("by-stub-key", "Remove(new Folder { Id = 1 }) with nothing loaded.", Docs, r =>
        {
            r.Db.Remove(new Folder { Id = 1, Name = "f1" });
            r.Save();
        });
        yield return C("children-removed-by-hand-after-parent", "Remove(folder) first, then Remove each doc and page by hand: the call order is parent first.", Docs, r =>
        {
            var f = r.Db.Set<Folder>().Include(x => x.Docs).ThenInclude(d => d.Pages).Single(x => x.Id == 1);
            r.Db.Remove(f);
            foreach (var d in f.Docs.ToList()) { r.Db.Remove(d); foreach (var p in d.Pages.ToList()) r.Db.Remove(p); }
            r.Save();
        });
        yield return C("optional-clientsetnull-loaded", "Optional FK, default behaviour (ClientSetNull), children loaded.", Kids<Memo>(f => f.Memos), r =>
        {
            var f = F(r); _ = Load<Memo>(r);
            r.Db.Remove(f);
            r.Tracker("tracker after Remove, before SaveChanges");
            r.Save();
        });
        yield return C("optional-clientsetnull-not-loaded", "The same, children not loaded: the database has no ON DELETE action.", Kids<Memo>(f => f.Memos), r =>
        {
            r.Db.Remove(F(r));
            r.Save();
        });
        yield return C("optional-clientsetnull-partly-loaded", "Only memo 2 loaded.", Kids<Memo>(f => f.Memos), r =>
        {
            var f = F(r); _ = r.Db.Set<Memo>().Single(x => x.Id == 2);
            r.Db.Remove(f);
            r.Save();
        });
        yield return C("optional-setnull-loaded", "Optional FK, DeleteBehavior.SetNull, children loaded.", Kids<Note>(f => f.Notes), r =>
        {
            var f = F(r); _ = Load<Note>(r);
            r.Db.Remove(f); r.Save();
        });
        yield return C("optional-setnull-not-loaded", "DeleteBehavior.SetNull, children not loaded: the database sets null.", Kids<Note>(f => f.Notes), r =>
        {
            r.Db.Remove(F(r)); r.Save();
        });
        yield return C("optional-cascade-loaded", "Optional FK with DeleteBehavior.Cascade, children loaded.", Kids<Clip>(f => f.Clips), r =>
        {
            var f = F(r); _ = Load<Clip>(r);
            r.Db.Remove(f); r.Save();
        });
        yield return C("restrict-loaded", "Required FK, DeleteBehavior.Restrict, children loaded.", Kids<Pin>(f => f.Pins), r =>
        {
            var f = F(r); _ = Load<Pin>(r);
            r.Db.Remove(f); r.Save();
        });
        yield return C("restrict-not-loaded", "Restrict, children not loaded: the database refuses.", Kids<Pin>(f => f.Pins), r =>
        {
            r.Db.Remove(F(r)); r.Save();
        });
        yield return C("clientcascade-loaded", "Required FK, DeleteBehavior.ClientCascade, children loaded.", Kids<Stub>(f => f.Stubs), r =>
        {
            var f = F(r); _ = Load<Stub>(r);
            r.Db.Remove(f); r.Save();
        });
        yield return C("clientcascade-not-loaded", "ClientCascade, children not loaded.", Kids<Stub>(f => f.Stubs), r =>
        {
            r.Db.Remove(F(r)); r.Save();
        });
        yield return C("orphan-required", "Required FK: remove one doc (pages loaded) from folder.Docs, no Remove call.", Docs, r =>
        {
            var f = r.Db.Set<Folder>().Include(x => x.Docs).ThenInclude(d => d.Pages).Single(x => x.Id == 1);
            f.Docs.Remove(f.Docs.Single(d => d.Id == 1));
            r.Save();
        });
        yield return C("orphan-required-clear", "Required FK: folder.Docs.Clear(), pages not loaded.", Docs, r =>
        {
            var f = r.Db.Set<Folder>().Include(x => x.Docs).Single(x => x.Id == 1);
            f.Docs.Clear();
            r.Save();
        });
        yield return C("orphan-optional", "Optional FK (ClientSetNull): remove one memo from folder.Memos.", Kids<Memo>(f => f.Memos), r =>
        {
            var f = r.Db.Set<Folder>().Include(x => x.Memos).Single(x => x.Id == 1);
            f.Memos.Remove(f.Memos.Single(d => d.Id == 2));
            r.Save();
        });
        yield return C("orphan-optional-cascade", "Optional FK with Cascade: remove one clip from folder.Clips. Deleted or set to null?", Kids<Clip>(f => f.Clips), r =>
        {
            var f = r.Db.Set<Folder>().Include(x => x.Clips).Single(x => x.Id == 1);
            f.Clips.Remove(f.Clips.Single(d => d.Id == 2));
            r.Save();
        });
        yield return C("orphan-required-moved", "A doc is taken out of folder 1 and added to folder 2: an update, not a delete.", Docs, r =>
        {
            var folders = r.Db.Set<Folder>().Include(x => x.Docs).AsEnumerable().OrderBy(f => f.Id).ToList();
            var d = folders[0].Docs.Single(x => x.Id == 1);
            folders[0].Docs.Remove(d); folders[1].Docs.Add(d);
            r.Save();
        });
        yield return C("reference-nulled-required", "Required FK: doc.Folder = null on a loaded doc.", Docs, r =>
        {
            var d = r.Db.Set<Doc>().Include(x => x.Folder).Single(x => x.Id == 3);
            d.Folder = null;
            r.Save();
        });
        yield return C("parent-removed-new-child", "Remove a loaded folder, then add a new doc to its collection.", Docs, r =>
        {
            var f = r.Db.Set<Folder>().Include(x => x.Docs).Single(x => x.Id == 2);
            r.Db.Remove(f);
            f.Docs.Add(new Doc { Name = "new" });
            r.Tracker("tracker before SaveChanges (no DetectChanges yet)");
            r.Save();
        });
        yield return C("parent-removed-new-child-by-fk", "Remove a folder, then Add a new doc with FolderId of that folder.", Docs, r =>
        {
            r.Db.Remove(F(r, 2));
            r.Db.Add(new Doc { Name = "new", FolderId = 2 });
            r.Save();
        });
        yield return C("new-child-then-parent-removed", "Add a new doc for folder 2 first, then Remove folder 2.", Docs, r =>
        {
            var f = F(r, 2);
            r.Db.Add(new Doc { Name = "new", FolderId = 2 });
            r.Db.Remove(f);
            r.Tracker("tracker after Remove, before SaveChanges");
            r.Save();
        });
        yield return C("parent-removed-child-moved", "Docs loaded; doc 1 moved to folder 2 by FK, then folder 1 removed.", Docs, r =>
        {
            var f = r.Db.Set<Folder>().Include(x => x.Docs).Single(x => x.Id == 1);
            f.Docs.Single(d => d.Id == 1).FolderId = 2;
            r.Db.Remove(f);
            r.Save();
        });
        yield return C("two-parents", "Remove folder 2 and then folder 1, all docs loaded. Order of parents and of their children.", Docs, r =>
        {
            var folders = r.Db.Set<Folder>().Include(x => x.Docs).AsEnumerable().OrderByDescending(f => f.Id).ToList();
            foreach (var f in folders) r.Db.Remove(f);
            r.Save();
        });
    }
}
