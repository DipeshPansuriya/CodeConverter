using Microsoft.EntityFrameworkCore;

public static partial class Cases
{
    static Action<Db> People => db =>
    {
        foreach (var n in new[] { "u1", "u2", "u3" }) { db.Add(new User { Name = n }); db.SaveChanges(); }
        foreach (var t in new[] { "x", "y" }) { db.Add(new Article { Title = t }); db.SaveChanges(); }
        foreach (var l in new[] { "red", "blue" }) db.Add(new Label { Id = l });
    };
    static Action<Db> Linked => db =>
    {
        People(db); db.SaveChanges();
        foreach (var u in new[] { 1, 2 }) foreach (var a in new[] { 1, 2 }) db.Add(new Favourite { UserId = u, ArticleId = a });
        db.Add(new Follow { FollowerId = 1, FollowedId = 2 });
        db.Add(new Follow { FollowerId = 2, FollowedId = 1 });
        db.Add(new Follow { FollowerId = 1, FollowedId = 3 });
        var article = db.Set<Article>().Include(a => a.Labels).Single(a => a.Id == 1);
        article.Labels.AddRange(db.Set<Label>().ToList());
    };

    static IEnumerable<Case> Joins()
    {
        Case C(string name, string what, Action<Db> seed, Action<Run> act) => new("join-" + name, what, seed, act);
        Article WithLabels(Run r, int id) => r.Db.Set<Article>().Include(a => a.Labels).Single(a => a.Id == id);

        yield return C("favourite-add", "Add favourites by FK values as (3,2), (1,2), (3,1), (1,1).", People, r =>
        {
            foreach (var (u, a) in new[] { (3, 2), (1, 2), (3, 1), (1, 1) }) r.Db.Add(new Favourite { UserId = u, ArticleId = a });
            r.Save();
        });
        yield return C("favourite-new-both", "Favourite of a new article by a new user, added through the join row only.", null, r =>
        {
            r.Db.Add(new Favourite { User = new User { Name = "u" }, Article = new Article { Title = "t" } });
            r.Save();
        });
        yield return C("favourite-remove-loaded", "Read one favourite and Remove it.", Linked, r =>
        {
            r.Db.Remove(One<Favourite>(r, 2, 1));
            r.Save();
        });
        yield return C("favourite-remove-stub", "Remove(new Favourite { keys }) without reading.", Linked, r =>
        {
            r.Db.Remove(new Favourite { UserId = 2, ArticleId = 1 });
            r.Save();
        });
        yield return C("favourite-remove-from-collection", "Remove the join row from user.Favourites.", Linked, r =>
        {
            var u = r.Db.Set<User>().Include(x => x.Favourites).Single(x => x.Id == 1);
            u.Favourites.RemoveAll(f => f.ArticleId == 2);
            r.Save();
        });
        yield return C("favourite-add-duplicate-unseen", "Add a favourite that the database already holds and the context has not read.", Linked, r =>
        {
            r.Db.Add(new Favourite { UserId = 1, ArticleId = 1 });
            r.Save();
        });
        yield return C("favourite-add-duplicate-tracked", "Add a favourite with the key of a tracked one.", Linked, r =>
        {
            _ = One<Favourite>(r, 1, 1);
            r.Db.Add(new Favourite { UserId = 1, ArticleId = 1 });
            r.Save();
        });
        yield return C("follow-add-remove", "Follow and unfollow in one save: add (3,1), delete (1,2), add (2,3).", Linked, r =>
        {
            r.Db.Add(new Follow { FollowerId = 3, FollowedId = 1 });
            r.Db.Remove(One<Follow>(r, 1, 2));
            r.Db.Add(new Follow { FollowerId = 2, FollowedId = 3 });
            r.Save();
        });
        yield return C("user-delete-loaded", "Remove a user with favourites and follows loaded.", Linked, r =>
        {
            var u = r.Db.Set<User>().Include(x => x.Favourites).Include(x => x.Following).Single(x => x.Id == 1);
            r.Db.Remove(u);
            r.Save();
        });
        yield return C("tag-add-existing", "Add two stored labels to article 2 (red first).", People, r =>
        {
            var a = WithLabels(r, 2);
            a.Labels.Add(One<Label>(r, "red")); a.Labels.Add(One<Label>(r, "blue"));
            r.Save();
        });
        yield return C("tag-new-article", "New article with two new labels and one stored label.", People, r =>
        {
            var stored = One<Label>(r, "red");
            r.Db.Add(new Article { Title = "n", Labels = [new Label { Id = "zeta" }, stored, new Label { Id = "alpha" }] });
            r.Save();
        });
        yield return C("tag-from-label-side", "Add an article to label.Articles.", People, r =>
        {
            var l = r.Db.Set<Label>().Include(x => x.Articles).Single(x => x.Id == "red");
            l.Articles.Add(One<Article>(r, 2)); l.Articles.Add(One<Article>(r, 1));
            r.Save();
        });
        yield return C("tag-remove", "Remove one label from article.Labels: the label stays, the join row goes.", Linked, r =>
        {
            var a = WithLabels(r, 1);
            a.Labels.Remove(a.Labels.Single(l => l.Id == "red"));
            r.Save();
        });
        yield return C("tag-clear-and-readd", "Labels cleared and one added back before the save.", Linked, r =>
        {
            var a = WithLabels(r, 1);
            var red = a.Labels.Single(l => l.Id == "red");
            a.Labels.Clear(); a.Labels.Add(red);
            r.Save();
        });
        yield return C("article-delete-loaded", "Remove an article with its labels loaded.", Linked, r =>
        {
            r.Db.Remove(WithLabels(r, 1));
            r.Save();
        });
        yield return C("article-delete-not-loaded", "Remove an article with nothing else loaded: the database cascades the join rows.", Linked, r =>
        {
            r.Db.Remove(One<Article>(r, 1));
            r.Save();
        });
    }
}
