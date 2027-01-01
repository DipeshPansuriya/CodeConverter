using Microsoft.EntityFrameworkCore;

public static partial class Cases
{
    static Action<Db> Authors => db =>
    {
        db.Add(new Author { Name = "a1", Books = [new Book { Title = "b1" }] }); db.SaveChanges();
        db.Add(new Author { Name = "a2" }); db.SaveChanges();
        db.Add(new Author { Name = "a3" });
    };

    static IEnumerable<Case> Fixup()
    {
        Case C(string name, string what, Action<Run> act) => new("fix-" + name, what, Authors, act);
        Book Loaded(Run r) => r.Db.Set<Book>().Include(x => x.Author).Single(x => x.Id == 1);
        void Links(Run r, Book b) => r.Note($"after save: AuthorId={b.AuthorId}, Author={b.Author?.Name ?? "null"}, in that author's Books={b.Author?.Books.Contains(b)}");

        yield return C("by-navigation", "book.Author = a2.", r =>
        {
            var b = Loaded(r); b.Author = One<Author>(r, 2);
            r.Note($"before save: AuthorId={b.AuthorId}");
            r.Save(); Links(r, b);
        });
        yield return C("by-foreign-key", "book.AuthorId = 2 with author 2 tracked: the navigation follows at save.", r =>
        {
            var b = Loaded(r); _ = One<Author>(r, 2); b.AuthorId = 2;
            r.Note($"before save: Author={b.Author.Name}");
            r.Save(); Links(r, b);
        });
        yield return C("by-foreign-key-unloaded", "book.AuthorId = 2 with author 2 not tracked.", r =>
        {
            var b = Loaded(r); b.AuthorId = 2;
            r.Save(); Links(r, b);
        });
        yield return C("conflict", "book.Author = a2 and book.AuthorId = 3 (navigation set first).", r =>
        {
            var b = Loaded(r); var a2 = One<Author>(r, 2); _ = One<Author>(r, 3);
            b.Author = a2; b.AuthorId = 3;
            r.Save(); Links(r, b);
        });
        yield return C("conflict-fk-first", "book.AuthorId = 3 and then book.Author = a2.", r =>
        {
            var b = Loaded(r); var a2 = One<Author>(r, 2); _ = One<Author>(r, 3);
            b.AuthorId = 3; b.Author = a2;
            r.Save(); Links(r, b);
        });
        yield return C("new-row-conflict", "New book with Author = a new author and AuthorId = 2.", r =>
        {
            var b = new Book { Title = "n", AuthorId = 2, Author = new Author { Name = "new" } };
            r.Db.Add(b);
            r.Save(); Links(r, b);
        });
        yield return C("new-row-by-fk", "New book with only AuthorId: navigation is set at Add from the tracked author.", r =>
        {
            var a = One<Author>(r, 2);
            var b = new Book { Title = "n", AuthorId = 2 };
            r.Db.Add(b);
            r.Note($"at Add: Author={b.Author?.Name ?? "null"}, a2.Books={a.Books.Count}");
            r.Save();
        });
        yield return C("collection-add-new", "author.Books.Add(new Book) without context.Add.", r =>
        {
            var a = r.Db.Set<Author>().Include(x => x.Books).Single(x => x.Id == 2);
            var b = new Book { Title = "n" };
            a.Books.Add(b);
            r.Save(); Links(r, b);
        });
        yield return C("collection-add-loaded", "a2.Books.Add(book of a1): the book moves.", r =>
        {
            var a = r.Db.Set<Author>().Include(x => x.Books).Single(x => x.Id == 2);
            var b = Loaded(r);
            a.Books.Add(b);
            r.Save(); Links(r, b);
        });
        yield return C("collection-add-key-set", "author.Books.Add of an untracked object whose generated key is set: update, not insert.", r =>
        {
            var a = r.Db.Set<Author>().Include(x => x.Books).Single(x => x.Id == 2);
            a.Books.Add(new Book { Id = 1, Title = "stub" });
            r.Save();
        });
        yield return C("read-again-after-change", "Change a tracked row, query it again: same object, changed value kept, old value kept.", r =>
        {
            var b = r.Db.Set<Book>().Single(x => x.Id == 1);
            b.Title = "mine";
            var again = r.Db.Set<Book>().Single(x => x.Id == 1);
            r.Note($"same object={ReferenceEquals(b, again)}, Title={again.Title}");
            r.Save();
        });
        yield return C("read-again-after-other-writer", "Someone else changes the row; this context reads it again, then changes another column.", r =>
        {
            var b = r.Db.Set<Book>().Single(x => x.Id == 1);
            r.Other(db => db.Set<Book>().Single(x => x.Id == 1).Title = "theirs");
            var again = r.Db.Set<Book>().Single(x => x.Id == 1);
            r.Note($"read again gives Title={again.Title}");
            b.AuthorId = 2;
            r.Save();
        });
        yield return C("query-by-value-after-change", "After a change, a query for the new value does not find the row (SQL sees the old one).", r =>
        {
            var b = r.Db.Set<Book>().Single(x => x.Id == 1);
            b.Title = "mine";
            r.Note($"rows with Title 'mine'={r.Db.Set<Book>().Count(x => x.Title == "mine")}, with 'b1'={r.Db.Set<Book>().Where(x => x.Title == "b1").ToList().Count}");
            r.Save();
        });
        yield return C("late-load-fixes-up", "Load books, then authors: navigations join up without Include.", r =>
        {
            var b = r.Db.Set<Book>().Single(x => x.Id == 1);
            r.Note($"before: Author={b.Author?.Name ?? "null"}");
            _ = r.Db.Set<Author>().ToList();
            r.Note($"after: Author={b.Author?.Name ?? "null"}");
            r.Save();
        });
        yield return C("update-call", "context.Update on a tracked, unchanged row writes every non-key column.", r =>
        {
            r.Db.Update(r.Db.Set<Book>().Single(x => x.Id == 1));
            r.Save();
        });
    }
}
