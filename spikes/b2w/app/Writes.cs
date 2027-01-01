using Microsoft.AspNetCore.Mvc;
using Microsoft.EntityFrameworkCore;

namespace Shop;

[Route("shop")]
public class ShopWrites(ShopContext context) : ControllerBase
{
    // add one row; count and new id come back
    [HttpPost("AddOne")]
    public async Task<List<int>> AddOne()
    {
        var author = new Author { Email = "dan@x", Name = "dan" };
        context.Authors.Add(author);
        var saved = await context.SaveChangesAsync();
        return new List<int> { saved, author.Id };
    }

    // add a parent with children by navigation; ids and foreign keys fixed up in the objects
    [HttpPost("AddGraph")]
    public async Task<List<int>> AddGraph()
    {
        var article = new Article { Slug = "new", Title = "New", AuthorId = 1 };
        article.Comments.Add(new Comment { Body = "first" });
        article.Comments.Add(new Comment { Body = "second", AuthorId = 2 });
        article.Tags.Add(new ArticleTag { TagId = "c" });
        context.Articles.Add(article);
        var saved = await context.SaveChangesAsync();
        return new List<int> { saved, article.Id, article.Comments[0].Id, article.Comments[0].ArticleId, article.Comments[1].Id, article.Tags[0].ArticleId };
    }

    // new child that brings a new parent: parent is inserted first
    [HttpPost("AddNewParent")]
    public async Task<List<int>> AddNewParent()
    {
        var comment = new Comment { Body = "c", Article = new Article { Slug = "p", Title = "P", Author = new Author { Email = "eve@x", Name = "eve" } } };
        context.Comments.Add(comment);
        var saved = await context.SaveChangesAsync();
        return new List<int> { saved, comment.Id, comment.ArticleId, comment.Article.AuthorId };
    }

    // three rows at once: ids follow the order of adding
    [HttpPost("AddMany")]
    public async Task<List<int>> AddMany()
    {
        var a = new Sample { Text = "a", At = new DateTime(2001, 1, 1, 0, 0, 0, DateTimeKind.Utc) };
        var b = new Sample { Text = "b", At = new DateTime(2001, 1, 2, 0, 0, 0, DateTimeKind.Utc) };
        var c = new Sample { Text = "c", At = new DateTime(2001, 1, 3, 0, 0, 0, DateTimeKind.Utc) };
        context.Samples.AddRange(a, b, c);
        await context.SaveChangesAsync();
        return new List<int> { a.Id, b.Id, c.Id };
    }

    // rows of several tables added in an unhelpful order: EF sorts by dependency
    [HttpPost("AddMixedKinds")]
    public async Task<List<int>> AddMixedKinds()
    {
        context.ArticleTags.Add(new ArticleTag { ArticleId = 2, TagId = "z" });
        context.Folders.Add(new Folder { Name = "f3" });
        context.Tags.Add(new Tag { TagId = "z" });
        var saved = await context.SaveChangesAsync();
        return new List<int> { saved };
    }

    // join rows added and removed in one save (RealWorld article edit)
    [HttpPost("JoinAddRemove")]
    public async Task<int> JoinAddRemove()
    {
        var article = await context.Articles.Include(x => x.Tags).FirstAsync(x => x.Id == 1);
        var gone = article.Tags.First(x => x.TagId == "a");
        context.ArticleTags.Add(new ArticleTag { Article = article, TagId = "c" });
        context.ArticleTags.Remove(gone);
        var saved = await context.SaveChangesAsync();
        return saved;
    }

    // one changed column: only that column is written
    [HttpPost("ChangeOne")]
    public async Task<int> ChangeOne()
    {
        var sample = await context.Samples.FirstAsync(x => x.Id == 1);
        sample.Text = "changed";
        return await context.SaveChangesAsync();
    }

    // nothing changed: no statement, 0
    [HttpPost("ChangeNothing")]
    public async Task<int> ChangeNothing()
    {
        var sample = await context.Samples.FirstAsync(x => x.Id == 1);
        return await context.SaveChangesAsync();
    }

    // a column assigned the value it has: no statement
    [HttpPost("AssignSame")]
    public async Task<int> AssignSame()
    {
        var sample = await context.Samples.FirstAsync(x => x.Id == 1);
        sample.Text = "one";
        sample.Count = 1;
        return await context.SaveChangesAsync();
    }

    // changed and changed back before the save: no statement
    [HttpPost("ChangeAndBack")]
    public async Task<int> ChangeAndBack()
    {
        var sample = await context.Samples.FirstAsync(x => x.Id == 1);
        sample.Text = "other";
        sample.Text = "one";
        return await context.SaveChangesAsync();
    }

    // a nullable column set to null
    [HttpPost("SetNull")]
    public async Task<int> SetNull()
    {
        var sample = await context.Samples.FirstAsync(x => x.Id == 1);
        sample.Note = null;
        return await context.SaveChangesAsync();
    }

    // foreign key changed by assigning the navigation
    [HttpPost("MoveByNavigation")]
    public async Task<List<int>> MoveByNavigation()
    {
        var comment = await context.Comments.FirstAsync(x => x.Id == 1);
        var target = await context.Articles.FirstAsync(x => x.Id == 2);
        comment.Article = target;
        var saved = await context.SaveChangesAsync();
        return new List<int> { saved, comment.ArticleId };
    }

    // remove one loaded row
    [HttpPost("RemoveOne")]
    public async Task<int> RemoveOne()
    {
        var comment = await context.Comments.FirstAsync(x => x.Id == 1);
        context.Comments.Remove(comment);
        return await context.SaveChangesAsync();
    }

    // parent removed, children not loaded: the database cascades, count is 1
    [HttpPost("CascadeByDatabase")]
    public async Task<int> CascadeByDatabase()
    {
        var article = await context.Articles.FirstAsync(x => x.Id == 1);
        context.Articles.Remove(article);
        return await context.SaveChangesAsync();
    }

    // parent removed with children loaded: EF deletes the children first and counts them
    [HttpPost("CascadeLoaded")]
    public async Task<int> CascadeLoaded()
    {
        var article = await context.Articles.Include(x => x.Comments).Include(x => x.Tags).FirstAsync(x => x.Id == 1);
        context.Articles.Remove(article);
        return await context.SaveChangesAsync();
    }

    // ClientCascade with children loaded: only EF deletes them
    [HttpPost("CascadeByClient")]
    public async Task<int> CascadeByClient()
    {
        var folder = await context.Folders.Include(x => x.Entries).FirstAsync(x => x.Id == 1);
        context.Folders.Remove(folder);
        return await context.SaveChangesAsync();
    }

    // ClientCascade with children not loaded: the database refuses
    [HttpPost("CascadeClientNotLoaded")]
    public async Task<int> CascadeClientNotLoaded()
    {
        var folder = await context.Folders.FirstAsync(x => x.Id == 1);
        context.Folders.Remove(folder);
        return await context.SaveChangesAsync();
    }

    // optional relation: loaded children get null before the parent is deleted
    [HttpPost("OptionalChildrenSetNull")]
    public async Task<int> OptionalChildrenSetNull()
    {
        var author = await context.Authors.Include(x => x.Comments).FirstAsync(x => x.Id == 3);
        context.Authors.Remove(author);
        return await context.SaveChangesAsync();
    }

    // Restrict: deleting a parent that has rows fails
    [HttpPost("RestrictedDelete")]
    public async Task<int> RestrictedDelete()
    {
        var author = await context.Authors.FirstAsync(x => x.Id == 1);
        context.Authors.Remove(author);
        return await context.SaveChangesAsync();
    }

    // Restrict with the children loaded: EF itself refuses
    [HttpPost("RestrictedDeleteLoaded")]
    public async Task<int> RestrictedDeleteLoaded()
    {
        var author = await context.Authors.Include(x => x.Articles).FirstAsync(x => x.Id == 1);
        context.Authors.Remove(author);
        return await context.SaveChangesAsync();
    }

    // required child taken out of the parent list: EF deletes it
    [HttpPost("OrphanRemoved")]
    public async Task<int> OrphanRemoved()
    {
        var article = await context.Articles.Include(x => x.Comments).FirstAsync(x => x.Id == 1);
        var first = article.Comments.First(x => x.Id == 1);
        article.Comments.Remove(first);
        return await context.SaveChangesAsync();
    }

    // required child with no parent set
    [HttpPost("ChildWithoutParent")]
    public async Task<int> ChildWithoutParent()
    {
        context.Comments.Add(new Comment { Body = "lost" });
        return await context.SaveChangesAsync();
    }

    // foreign key to a row that does not exist
    [HttpPost("ForeignKeyViolation")]
    public async Task<int> ForeignKeyViolation()
    {
        context.Articles.Add(new Article { Slug = "x", Title = "X", AuthorId = 999 });
        return await context.SaveChangesAsync();
    }

    // remove a join row and add one with the same key in one save
    [HttpPost("RemoveThenAddSameKey")]
    public async Task<int> RemoveThenAddSameKey()
    {
        var row = await context.ArticleTags.FirstAsync(x => x.ArticleId == 1 && x.TagId == "a");
        context.ArticleTags.Remove(row);
        context.ArticleTags.Add(new ArticleTag { ArticleId = 1, TagId = "a" });
        return await context.SaveChangesAsync();
    }

    // two new objects with one key: refused at Add, before any statement
    [HttpPost("AddSameKeyTwice")]
    public async Task<int> AddSameKeyTwice()
    {
        context.Tags.Add(new Tag { TagId = "q" });
        context.Tags.Add(new Tag { TagId = "q" });
        return await context.SaveChangesAsync();
    }

    // one row loaded twice is one object: a change through the first is seen through the second
    [HttpPost("LoadedTwice")]
    public async Task<List<string>> LoadedTwice()
    {
        var first = await context.Samples.FirstAsync(x => x.Id == 1);
        var second = await context.Samples.FirstAsync(x => x.Id == 1);
        first.Text = "via first";
        var seen = second.Text;
        await context.SaveChangesAsync();
        return new List<string> { seen };
    }

    // tracked query after an unsaved change: filtered by stored values, returns the changed object
    [HttpPost("QueryAfterChange")]
    public async Task<List<string>> QueryAfterChange()
    {
        var sample = await context.Samples.FirstAsync(x => x.Id == 1);
        sample.Text = "unsaved";
        var again = await context.Samples.FirstAsync(x => x.Text == "one");
        var count = await context.Samples.CountAsync(x => x.Text == "unsaved");
        return new List<string> { again.Text, count.ToString() };
    }

    // a change to an AsNoTracking object is not saved
    [HttpPost("NoTrackingChange")]
    public async Task<int> NoTrackingChange()
    {
        var sample = await context.Samples.AsNoTracking().FirstAsync(x => x.Id == 1);
        sample.Text = "ignored";
        return await context.SaveChangesAsync();
    }

    // Update() on a new object with a key: every column is written
    [HttpPost("UpdateDetached")]
    public async Task<int> UpdateDetached()
    {
        var sample = new Sample { Id = 1, Text = "replaced", At = new DateTime(2002, 2, 2, 0, 0, 0, DateTimeKind.Utc) };
        context.Samples.Update(sample);
        return await context.SaveChangesAsync();
    }

    // Update() on a key that is not stored
    [HttpPost("UpdateMissing")]
    public async Task<int> UpdateMissing()
    {
        var sample = new Sample { Id = 999, Text = "ghost", At = new DateTime(2002, 2, 2, 0, 0, 0, DateTimeKind.Utc) };
        context.Samples.Update(sample);
        return await context.SaveChangesAsync();
    }

    // Update() on an object without a key value: it is inserted
    [HttpPost("UpdateWithoutKey")]
    public async Task<List<int>> UpdateWithoutKey()
    {
        var sample = new Sample { Text = "fresh", At = new DateTime(2002, 2, 2, 0, 0, 0, DateTimeKind.Utc) };
        context.Samples.Update(sample);
        var saved = await context.SaveChangesAsync();
        return new List<int> { saved, sample.Id };
    }

    // Update() on a tracked unchanged object: every column is written
    [HttpPost("UpdateTracked")]
    public async Task<int> UpdateTracked()
    {
        var sample = await context.Samples.FirstAsync(x => x.Id == 1);
        context.Samples.Update(sample);
        return await context.SaveChangesAsync();
    }

    // Attach() then change: only the changed column, without a read
    [HttpPost("AttachThenChange")]
    public async Task<int> AttachThenChange()
    {
        var sample = new Sample { Id = 2, Text = "two", At = new DateTime(2001, 1, 1, 0, 0, 0, DateTimeKind.Utc) };
        context.Samples.Attach(sample);
        sample.Count = 7;
        return await context.SaveChangesAsync();
    }

    // two saves in one request: the second writes only the later change
    [HttpPost("TwoSaves")]
    public async Task<List<int>> TwoSaves()
    {
        var sample = new Sample { Text = "s", At = new DateTime(2001, 1, 1, 0, 0, 0, DateTimeKind.Utc) };
        context.Samples.Add(sample);
        var first = await context.SaveChangesAsync();
        sample.Count = 2;
        var second = await context.SaveChangesAsync();
        return new List<int> { first, second, sample.Id };
    }

    // third insert breaks a unique index: nothing of the save is stored
    [HttpPost("FailHalfway")]
    public async Task<int> FailHalfway()
    {
        context.Tags.Add(new Tag { TagId = "kept-out" });
        context.Authors.Add(new Author { Email = "new@x", Name = "n" });
        context.Authors.Add(new Author { Email = "ann@x", Name = "dup" });
        return await context.SaveChangesAsync();
    }

    // after a caught failure the tracker still holds the changes; drop the bad one and save again
    [HttpPost("SaveAgainAfterFailure")]
    public async Task<List<int>> SaveAgainAfterFailure()
    {
        var good = new Author { Email = "good@x", Name = "g" };
        var bad = new Author { Email = "ann@x", Name = "dup" };
        context.Authors.Add(good);
        context.Authors.Add(bad);
        var idAfterFailure = -1;
        try
        {
            await context.SaveChangesAsync();
        }
        catch (DbUpdateException)
        {
            idAfterFailure = good.Id;
            context.Authors.Remove(bad);
        }
        var saved = await context.SaveChangesAsync();
        return new List<int> { idAfterFailure, saved, good.Id };
    }

    // another session changes a different column between load and save: it survives
    [HttpPost("OtherChangesOtherColumn")]
    public async Task<int> OtherChangesOtherColumn()
    {
        var sample = await context.Samples.FirstAsync(x => x.Id == 1);
        await OtherSession.Execute("UPDATE \"Samples\" SET \"Count\" = 50 WHERE \"Id\" = 1");
        sample.Text = "mine";
        return await context.SaveChangesAsync();
    }

    // another session changes the same column: the last write wins
    [HttpPost("OtherChangesSameColumn")]
    public async Task<int> OtherChangesSameColumn()
    {
        var sample = await context.Samples.FirstAsync(x => x.Id == 1);
        await OtherSession.Execute("UPDATE \"Samples\" SET \"Text\" = 'theirs' WHERE \"Id\" = 1");
        sample.Text = "mine";
        return await context.SaveChangesAsync();
    }

    // row deleted by another session, then saved: concurrency error
    [HttpPost("OtherDeletesThenUpdate")]
    public async Task<int> OtherDeletesThenUpdate()
    {
        var sample = await context.Samples.FirstAsync(x => x.Id == 1);
        await OtherSession.Execute("DELETE FROM \"Samples\" WHERE \"Id\" = 1");
        sample.Text = "mine";
        return await context.SaveChangesAsync();
    }

    // row deleted by another session, then removed: concurrency error
    [HttpPost("OtherDeletesThenDelete")]
    public async Task<int> OtherDeletesThenDelete()
    {
        var sample = await context.Samples.FirstAsync(x => x.Id == 1);
        await OtherSession.Execute("DELETE FROM \"Samples\" WHERE \"Id\" = 1");
        context.Samples.Remove(sample);
        return await context.SaveChangesAsync();
    }

    // concurrency token: the old value is in the WHERE
    [HttpPost("TokenUpdate")]
    public async Task<int> TokenUpdate()
    {
        var ticket = await context.Tickets.FirstAsync(x => x.Id == 1);
        ticket.Priority = 9;
        ticket.Version = ticket.Version + 1;
        return await context.SaveChangesAsync();
    }

    // concurrency token changed by another session: refused, their row stays
    [HttpPost("TokenConflict")]
    public async Task<int> TokenConflict()
    {
        var ticket = await context.Tickets.FirstAsync(x => x.Id == 1);
        await OtherSession.Execute("UPDATE \"Tickets\" SET \"Version\" = 8 WHERE \"Id\" = 1");
        ticket.Priority = 9;
        return await context.SaveChangesAsync();
    }

    // explicit transaction, two saves, commit
    [HttpPost("TransactionCommit")]
    public async Task<List<int>> TransactionCommit()
    {
        using var transaction = await context.Database.BeginTransactionAsync();
        var folder = new Folder { Name = "t" };
        context.Folders.Add(folder);
        await context.SaveChangesAsync();
        context.Entries.Add(new Entry { Name = "e", FolderId = folder.Id });
        await context.SaveChangesAsync();
        await transaction.CommitAsync();
        return new List<int> { folder.Id };
    }

    // rollback after a save: nothing stored, the object keeps its id
    [HttpPost("TransactionRollback")]
    public async Task<List<int>> TransactionRollback()
    {
        using var transaction = await context.Database.BeginTransactionAsync();
        var folder = new Folder { Name = "t" };
        context.Folders.Add(folder);
        await context.SaveChangesAsync();
        await transaction.RollbackAsync();
        return new List<int> { folder.Id };
    }

    // exception after a save inside a transaction: rolled back by dispose
    [HttpPost("ThrowAfterSave")]
    public async Task<int> ThrowAfterSave()
    {
        using var transaction = await context.Database.BeginTransactionAsync();
        context.Folders.Add(new Folder { Name = "t" });
        var saved = await context.SaveChangesAsync();
        if (saved == 1)
        {
            throw new InvalidOperationException("stop");
        }
        await transaction.CommitAsync();
        return saved;
    }

    // a read inside the transaction sees the saved row
    [HttpPost("ReadAfterSaveInTransaction")]
    public async Task<List<int>> ReadAfterSaveInTransaction()
    {
        using var transaction = await context.Database.BeginTransactionAsync();
        var before = await context.Folders.CountAsync();
        context.Folders.Add(new Folder { Name = "t" });
        await context.SaveChangesAsync();
        var after = await context.Folders.CountAsync();
        await transaction.RollbackAsync();
        var last = await context.Folders.CountAsync();
        return new List<int> { before, after, last };
    }

    // a failed save inside a transaction undoes only itself; earlier work can be committed
    [HttpPost("FailInsideTransaction")]
    public async Task<int> FailInsideTransaction()
    {
        using var transaction = await context.Database.BeginTransactionAsync();
        context.Folders.Add(new Folder { Name = "stays" });
        await context.SaveChangesAsync();
        var bad = new Author { Email = "ann@x", Name = "dup" };
        context.Authors.Add(bad);
        try
        {
            await context.SaveChangesAsync();
        }
        catch (DbUpdateException)
        {
            context.Authors.Remove(bad);
        }
        await transaction.CommitAsync();
        return await context.Folders.CountAsync();
    }

    // ExecuteUpdate writes at once and does not touch loaded objects
    [HttpPost("BulkUpdate")]
    public async Task<List<string>> BulkUpdate()
    {
        var sample = await context.Samples.FirstAsync(x => x.Id == 1);
        var rows = await context.Samples.Where(x => x.Id <= 2).ExecuteUpdateAsync(s => s.SetProperty(x => x.Text, "bulk").SetProperty(x => x.Count, x => x.Count + 1));
        var again = await context.Samples.FirstAsync(x => x.Id == 1);
        return new List<string> { rows.ToString(), sample.Text, again.Text };
    }

    // ExecuteDelete: database cascade applies, count is of the named table
    [HttpPost("BulkDelete")]
    public async Task<int> BulkDelete()
    {
        return await context.Articles.Where(x => x.Id == 1).ExecuteDeleteAsync();
    }

    // values the database makes are read back into the object
    [HttpPost("DefaultsFromDatabase")]
    public async Task<Gadget> DefaultsFromDatabase()
    {
        var gadget = new Gadget { Name = "g" };
        context.Gadgets.Add(gadget);
        await context.SaveChangesAsync();
        return gadget;
    }

    // given values win over defaults; 0 counts as not given
    [HttpPost("DefaultOverridden")]
    public async Task<Gadget> DefaultOverridden()
    {
        var gadget = new Gadget { Name = "g", Status = "", Qty = 0 };
        context.Gadgets.Add(gadget);
        await context.SaveChangesAsync();
        return gadget;
    }

    // computed column is read again after an update
    [HttpPost("ComputedAfterUpdate")]
    public async Task<List<int>> ComputedAfterUpdate()
    {
        var gadget = await context.Gadgets.FirstAsync(x => x.Id == 1);
        gadget.Qty = 7;
        await context.SaveChangesAsync();
        return new List<int> { gadget.Qty, gadget.Total };
    }

    // text longer than the column: SQLite stores it, PostgreSQL refuses
    [HttpPost("TooLong")]
    public async Task<int> TooLong()
    {
        var sample = await context.Samples.FirstAsync(x => x.Id == 1);
        sample.Code = "abcdefgh";
        return await context.SaveChangesAsync();
    }

    // more decimals than the column: the object keeps them, the engine decides what is stored
    [HttpPost("DecimalRounding")]
    public async Task<Sample> DecimalRounding()
    {
        var sample = new Sample { Text = "d", Amount = 2.345m, At = new DateTime(2001, 1, 1, 0, 0, 0, DateTimeKind.Utc) };
        context.Samples.Add(sample);
        await context.SaveChangesAsync();
        return sample;
    }

    // 1.50 against stored 1.5 is no change
    [HttpPost("DecimalScale")]
    public async Task<int> DecimalScale()
    {
        var sample = await context.Samples.FirstAsync(x => x.Id == 1);
        sample.Amount = 1.500m;
        return await context.SaveChangesAsync();
    }

    // a UTC date with ticks, with and without a converter
    [HttpPost("DateUtc")]
    public async Task<Sample> DateUtc()
    {
        var at = new DateTime(2001, 3, 4, 5, 6, 7, DateTimeKind.Utc).AddTicks(1234567);
        var sample = new Sample { Text = "u", At = at };
        context.Samples.Add(sample);
        await context.SaveChangesAsync();
        return sample;
    }

    // a date with no kind: SQLite stores it, PostgreSQL refuses
    [HttpPost("DateUnspecified")]
    public async Task<int> DateUnspecified()
    {
        context.Samples.Add(new Sample { Text = "n", At = new DateTime(2001, 3, 4, 5, 6, 7) });
        return await context.SaveChangesAsync();
    }

    // null and empty text stay different
    [HttpPost("NullAndEmpty")]
    public async Task<List<int>> NullAndEmpty()
    {
        var empty = new Sample { Text = "", Note = "", At = new DateTime(2001, 1, 1, 0, 0, 0, DateTimeKind.Utc) };
        var none = new Sample { Text = "", Note = null, At = new DateTime(2001, 1, 1, 0, 0, 0, DateTimeKind.Utc) };
        context.Samples.AddRange(empty, none);
        await context.SaveChangesAsync();
        var nulls = await context.Samples.CountAsync(x => x.Note == null);
        var empties = await context.Samples.CountAsync(x => x.Note == "");
        return new List<int> { nulls, empties };
    }

    // non-Latin text, emoji, quotes and trailing spaces
    [HttpPost("NonLatin")]
    public async Task<Sample> NonLatin()
    {
        var sample = new Sample { Text = "हिन्दी ગુજરાતી 中文 😀 it's \"q\"  ", At = new DateTime(2001, 1, 1, 0, 0, 0, DateTimeKind.Utc) };
        context.Samples.Add(sample);
        await context.SaveChangesAsync();
        return sample;
    }
}

[Route("conduit")]
public class ConduitWrites(ConduitContext context) : ControllerBase
{
    // a save through an overriding context that succeeds
    [HttpPost("OverrideSaves")]
    public async Task<List<int>> OverrideSaves()
    {
        var person = new Person { Username = "bob", Email = "bob@x", Phone = "2" };
        context.Persons.Add(person);
        var saved = await context.SaveChangesAsync();
        return new List<int> { saved, person.Id };
    }

    // unique violation becomes the app error with the field name from the message
    [HttpPost("UniqueMapped")]
    public async Task<int> UniqueMapped()
    {
        context.Persons.Add(new Person { Username = "new", Email = "ann@x", Phone = "3" });
        return await context.SaveChangesAsync();
    }

    // the same mapping on an update
    [HttpPost("UniqueMappedOnUpdate")]
    public async Task<int> UniqueMappedOnUpdate()
    {
        context.Persons.Add(new Person { Username = "bob", Email = "bob@x", Phone = "2" });
        await context.SaveChangesAsync();
        var bob = await context.Persons.FirstAsync(x => x.Username == "bob");
        bob.Username = "ann";
        return await context.SaveChangesAsync();
    }

    // a unique index the app does not know: the save error passes through
    [HttpPost("UniqueNotMapped")]
    public async Task<int> UniqueNotMapped()
    {
        context.Persons.Add(new Person { Username = "new", Email = "new@x", Phone = "1" });
        return await context.SaveChangesAsync();
    }
}

[Route("todo")]
public class TodoWrites(TodoContext context) : ControllerBase
{
    // audit interceptor fills created and modified on add
    [HttpPost("AuditAdd")]
    public async Task<List<string>> AuditAdd()
    {
        var item = new TodoItem { Title = "a" };
        context.TodoItems.Add(item);
        await context.SaveChangesAsync();
        return new List<string> { item.Id.ToString(), item.CreatedBy!, item.LastModifiedBy! };
    }

    // audit on update writes only the modified columns besides the change
    [HttpPost("AuditUpdate")]
    public async Task<int> AuditUpdate()
    {
        var item = await context.TodoItems.FirstAsync(x => x.Id == 1);
        item.Done = true;
        return await context.SaveChangesAsync();
    }

    // nothing changed: the audit writes nothing
    [HttpPost("AuditNoChange")]
    public async Task<int> AuditNoChange()
    {
        var item = await context.TodoItems.FirstAsync(x => x.Id == 1);
        return await context.SaveChangesAsync();
    }

    // event handled before the save: the handler row is in the same save and count
    [HttpPost("EventBeforeSave")]
    public async Task<int> EventBeforeSave()
    {
        var item = new TodoItem { Title = "e" };
        item.Pending.Add("created");
        context.TodoItems.Add(item);
        return await context.SaveChangesAsync();
    }

    // handler before the save throws: nothing stored
    [HttpPost("EventBeforeSaveFails")]
    public async Task<int> EventBeforeSaveFails()
    {
        var item = new TodoItem { Title = "e" };
        item.Pending.Add("boom");
        context.TodoItems.Add(item);
        return await context.SaveChangesAsync();
    }
}

[Route("order")]
public class OrderWrites(OrderContext context) : ControllerBase
{
    // event handled after the save: second save, the first count is returned
    [HttpPost("EventAfterSave")]
    public async Task<int> EventAfterSave()
    {
        context.Orders.Add(new Order { Buyer = "ann" });
        return await context.SaveChangesAsync();
    }

    // handler after the save throws: the first save stays stored
    [HttpPost("EventAfterSaveFails")]
    public async Task<int> EventAfterSaveFails()
    {
        context.Orders.Add(new Order { Buyer = "boom" });
        return await context.SaveChangesAsync();
    }
}

[Route("catalog")]
public class CatalogWrites(CatalogContext context) : ControllerBase
{
    // UseHiLo: the id is there after Add, before the save
    [HttpPost("HiLoIds")]
    public async Task<List<int>> HiLoIds()
    {
        var first = new CatalogItem { Name = "a" };
        var second = new CatalogItem { Name = "b" };
        context.CatalogItems.Add(first);
        context.CatalogItems.Add(second);
        var early = first.Id;
        await context.SaveChangesAsync();
        return new List<int> { early > 0 ? 1 : 0, first.Id, second.Id };
    }
}
