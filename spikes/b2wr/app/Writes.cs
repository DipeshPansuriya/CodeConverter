using System.Net;
using Microsoft.AspNetCore.Mvc;
using Microsoft.EntityFrameworkCore;

namespace Shop;

[Route("conduit")]
public class ConduitWrites(ConduitContext context) : ControllerBase
{
    // a new user; the generated key is the answer
    [HttpPost("Register")]
    public async Task<int> Register()
    {
        var person = new Person { Username = "cat", Email = "cat@x", Phone = "3" };
        context.Persons.Add(person);
        await context.SaveChangesAsync();
        return person.PersonId;
    }

    // duplicate user name: conflict
    [HttpPost("RegisterTakenName")]
    public async Task<int> RegisterTakenName()
    {
        context.Persons.Add(new Person { Username = "ann", Email = "new@x", Phone = "3" });
        return await context.SaveChangesAsync();
    }

    // duplicate email: conflict
    [HttpPost("RegisterTakenEmail")]
    public async Task<int> RegisterTakenEmail()
    {
        context.Persons.Add(new Person { Username = "new", Email = "ann@x", Phone = "3" });
        return await context.SaveChangesAsync();
    }

    // a unique index the override does not know
    [HttpPost("UnknownUnique")]
    public async Task<int> UnknownUnique()
    {
        context.Persons.Add(new Person { Username = "new", Email = "new@x", Phone = "1" });
        return await context.SaveChangesAsync();
    }

    // the second row fails: nothing stays
    [HttpPost("HalfFailed")]
    public async Task<int> HalfFailed()
    {
        context.Persons.Add(new Person { Username = "cat", Email = "cat@x", Phone = "3" });
        context.Persons.Add(new Person { Username = "ann", Email = "new@x", Phone = "4" });
        return await context.SaveChangesAsync();
    }

    // two saves, no transaction: the first stays
    [HttpPost("TwoSavesSecondFails")]
    public async Task<int> TwoSavesSecondFails()
    {
        context.Persons.Add(new Person { Username = "cat", Email = "cat@x", Phone = "3" });
        await context.SaveChangesAsync();
        context.Persons.Add(new Person { Username = "ann", Email = "new@x", Phone = "4" });
        return await context.SaveChangesAsync();
    }

    // two saves in one transaction: nothing stays
    [HttpPost("TwoSavesInTransaction")]
    public async Task<int> TwoSavesInTransaction()
    {
        await using var transaction = await context.Database.BeginTransactionAsync();
        context.Persons.Add(new Person { Username = "cat", Email = "cat@x", Phone = "3" });
        await context.SaveChangesAsync();
        context.Persons.Add(new Person { Username = "ann", Email = "new@x", Phone = "4" });
        await context.SaveChangesAsync();
        await transaction.CommitAsync();
        return 1;
    }

    // tag then person, two saves
    [HttpPost("TwoSavesBothWork")]
    public async Task<int> TwoSavesBothWork()
    {
        context.Tags.Add(new Tag { TagId = "b" });
        var first = await context.SaveChangesAsync();
        context.Persons.Add(new Person { Username = "cat", Email = "cat@x", Phone = "3" });
        var second = await context.SaveChangesAsync();
        return first + second;
    }

    // load the user, change it, save
    [HttpPost("UpdateUser")]
    public async Task<int> UpdateUser()
    {
        var person = await context.Persons.FirstAsync(x => x.PersonId == 2);
        person.Bio = "hello";
        await context.SaveChangesAsync();
        return person.PersonId;
    }

    // rename to a taken name: conflict
    [HttpPost("UpdateUserTakenName")]
    public async Task<int> UpdateUserTakenName()
    {
        var person = await context.Persons.FirstAsync(x => x.PersonId == 2);
        person.Username = "ann";
        return await context.SaveChangesAsync();
    }

    // user that is not there: 404
    [HttpPost("UpdateUserMissing")]
    public async Task<int> UpdateUserMissing()
    {
        var person = await context.Persons.Where(x => x.PersonId == 99).FirstOrDefaultAsync();
        if (person is null)
        {
            throw new RestException(HttpStatusCode.NotFound, "user", Constants.NOT_FOUND);
        }
        person.Bio = "x";
        return await context.SaveChangesAsync();
    }

    // favourite: join row added
    [HttpPost("FavoriteAdd")]
    public async Task<int> FavoriteAdd()
    {
        context.ArticleFavorites.Add(new ArticleFavorite { ArticleId = 2, PersonId = 1 });
        return await context.SaveChangesAsync();
    }

    // the join row is already there: the key refuses it
    [HttpPost("FavoriteDuplicate")]
    public async Task<int> FavoriteDuplicate()
    {
        context.ArticleFavorites.Add(new ArticleFavorite { ArticleId = 1, PersonId = 2 });
        return await context.SaveChangesAsync();
    }

    // as the favourite handler: find, then add if not there
    [HttpPost("FavoriteHandler")]
    public async Task<int> FavoriteHandler()
    {
        var article = await context.Articles.FirstOrDefaultAsync(x => x.Slug == "two");
        if (article == null)
        {
            throw new RestException(HttpStatusCode.NotFound, "article", Constants.NOT_FOUND);
        }
        var favorite = await context.ArticleFavorites.FirstOrDefaultAsync(x => x.ArticleId == article.ArticleId && x.PersonId == 2);
        if (favorite == null)
        {
            context.ArticleFavorites.Add(new ArticleFavorite { ArticleId = article.ArticleId, PersonId = 2 });
            await context.SaveChangesAsync();
        }
        return article.ArticleId;
    }

    // unfavourite: the loaded join row is removed
    [HttpPost("FavoriteRemove")]
    public async Task<int> FavoriteRemove()
    {
        var favorite = await context.ArticleFavorites.FirstAsync(x => x.ArticleId == 1 && x.PersonId == 2);
        context.ArticleFavorites.Remove(favorite);
        return await context.SaveChangesAsync();
    }

    // follow: join row of two users
    [HttpPost("FollowAdd")]
    public async Task<int> FollowAdd()
    {
        context.FollowedPeople.Add(new FollowedPeople { ObserverId = 1, TargetId = 2 });
        return await context.SaveChangesAsync();
    }

    // unfollow
    [HttpPost("FollowRemove")]
    public async Task<int> FollowRemove()
    {
        var followed = await context.FollowedPeople.FirstAsync(x => x.ObserverId == 2 && x.TargetId == 1);
        context.FollowedPeople.Remove(followed);
        return await context.SaveChangesAsync();
    }

    // comment on a row that is not there: foreign key
    [HttpPost("CommentOnMissingArticle")]
    public async Task<int> CommentOnMissingArticle()
    {
        context.Comments.Add(new Comment { Body = "x", ArticleId = 99, AuthorId = 1, CreatedAt = new DateTime(2002, 1, 1, 0, 0, 0, DateTimeKind.Utc) });
        return await context.SaveChangesAsync();
    }

    // comment: the generated id is the answer
    [HttpPost("CommentAdd")]
    public async Task<int> CommentAdd()
    {
        var comment = new Comment { Body = "x", ArticleId = 1, AuthorId = 1, CreatedAt = new DateTime(2002, 1, 1, 0, 0, 0, DateTimeKind.Utc) };
        context.Comments.Add(comment);
        await context.SaveChangesAsync();
        return comment.CommentId;
    }

    // as the comment handler: author and article by navigation
    [HttpPost("CommentAddByNavigation")]
    public async Task<int> CommentAddByNavigation()
    {
        var article = await context.Articles.Include(x => x.Comments).FirstOrDefaultAsync(x => x.Slug == "one");
        var author = await context.Persons.FirstAsync(x => x.PersonId == 2);
        var comment = new Comment { Author = author, Body = "x", CreatedAt = new DateTime(2002, 1, 1, 0, 0, 0, DateTimeKind.Utc) };
        context.Comments.Add(comment);
        article!.Comments.Add(comment);
        await context.SaveChangesAsync();
        return comment.CommentId;
    }

    // an article with its author by navigation (shadow key)
    [HttpPost("ArticleCreate")]
    public async Task<int> ArticleCreate()
    {
        var author = await context.Persons.FirstAsync(x => x.PersonId == 2);
        var article = new Article { Author = author, Slug = "three", Title = "Three" };
        context.Articles.Add(article);
        await context.SaveChangesAsync();
        return article.ArticleId;
    }

    // as the delete handler: with its author, then removed
    [HttpPost("ArticleDelete")]
    public async Task<int> ArticleDelete()
    {
        var article = await context.Articles.Include(x => x.Author).FirstOrDefaultAsync(x => x.Slug == "one")
            ?? throw new RestException(HttpStatusCode.NotFound, "article", Constants.NOT_FOUND);
        context.Articles.Remove(article);
        return await context.SaveChangesAsync();
    }

    // `?? throw` on the row that is changed, id 2
    [HttpPost("UpdateUserOrThrow")]
    public async Task<int> UpdateUserOrThrow()
    {
        var person = await context.Persons.FirstOrDefaultAsync(x => x.PersonId == 2)
            ?? throw new RestException(HttpStatusCode.NotFound, "user", Constants.NOT_FOUND);
        person.Bio = "hello";
        return await context.SaveChangesAsync();
    }

    // `?? throw` on the row that is changed, id 99
    [HttpPost("UpdateUserOrThrowMissing")]
    public async Task<int> UpdateUserOrThrowMissing()
    {
        var person = await context.Persons.FirstOrDefaultAsync(x => x.PersonId == 99)
            ?? throw new RestException(HttpStatusCode.NotFound, "user", Constants.NOT_FOUND);
        person.Bio = "hello";
        return await context.SaveChangesAsync();
    }

    [HttpPost("CommentDelete")]
    public async Task<int> CommentDelete()
    {
        var article = await context.Articles.Include(x => x.Comments).ThenInclude(x => x.Author).FirstOrDefaultAsync(x => x.Slug == "one")
            ?? throw new RestException(HttpStatusCode.NotFound, "article", Constants.NOT_FOUND);
        var comment = article.Comments.FirstOrDefault(x => x.CommentId == 1)
            ?? throw new RestException(HttpStatusCode.NotFound, "comment", Constants.NOT_FOUND);
        if (comment.Author?.PersonId != 2)
        {
            throw new RestException(HttpStatusCode.Forbidden, "comment", "forbidden");
        }
        context.Comments.Remove(comment);
        return await context.SaveChangesAsync();
    }

    [HttpPost("CommentDeleteNotOwner")]
    public async Task<int> CommentDeleteNotOwner()
    {
        var article = await context.Articles.Include(x => x.Comments).ThenInclude(x => x.Author).FirstOrDefaultAsync(x => x.Slug == "one")
            ?? throw new RestException(HttpStatusCode.NotFound, "article", Constants.NOT_FOUND);
        var comment = article.Comments.FirstOrDefault(x => x.CommentId == 1)
            ?? throw new RestException(HttpStatusCode.NotFound, "comment", Constants.NOT_FOUND);
        if (comment.Author?.PersonId != 1)
        {
            throw new RestException(HttpStatusCode.Forbidden, "comment", "forbidden");
        }
        context.Comments.Remove(comment);
        return await context.SaveChangesAsync();
    }

    [HttpPost("CommentDeleteMissing")]
    public async Task<int> CommentDeleteMissing()
    {
        var article = await context.Articles.Include(x => x.Comments).ThenInclude(x => x.Author).FirstOrDefaultAsync(x => x.Slug == "one")
            ?? throw new RestException(HttpStatusCode.NotFound, "article", Constants.NOT_FOUND);
        var comment = article.Comments.FirstOrDefault(x => x.CommentId == 99)
            ?? throw new RestException(HttpStatusCode.NotFound, "comment", Constants.NOT_FOUND);
        if (comment.Author?.PersonId != 2)
        {
            throw new RestException(HttpStatusCode.Forbidden, "comment", "forbidden");
        }
        context.Comments.Remove(comment);
        return await context.SaveChangesAsync();
    }

    [HttpPost("CommentDeleteNoArticle")]
    public async Task<int> CommentDeleteNoArticle()
    {
        var article = await context.Articles.Include(x => x.Comments).ThenInclude(x => x.Author).FirstOrDefaultAsync(x => x.Slug == "none")
            ?? throw new RestException(HttpStatusCode.NotFound, "article", Constants.NOT_FOUND);
        var comment = article.Comments.FirstOrDefault(x => x.CommentId == 1)
            ?? throw new RestException(HttpStatusCode.NotFound, "comment", Constants.NOT_FOUND);
        if (comment.Author?.PersonId != 2)
        {
            throw new RestException(HttpStatusCode.Forbidden, "comment", "forbidden");
        }
        context.Comments.Remove(comment);
        return await context.SaveChangesAsync();
    }

    [HttpPost("CommentDeleteTwice")]
    public async Task<int> CommentDeleteTwice()
    {
        var article = await context.Articles.Include(x => x.Comments).ThenInclude(x => x.Author).FirstOrDefaultAsync(x => x.Slug == "one")
            ?? throw new RestException(HttpStatusCode.NotFound, "article", Constants.NOT_FOUND);
        var comment = article.Comments.FirstOrDefault(x => x.CommentId == 1)
            ?? throw new RestException(HttpStatusCode.NotFound, "comment", Constants.NOT_FOUND);
        if (comment.Author?.PersonId != 2)
        {
            throw new RestException(HttpStatusCode.Forbidden, "comment", "forbidden");
        }
        context.Comments.Remove(comment);
        return await context.SaveChangesAsync();
    }

    [HttpPost("ArticleDeleteNotOwner")]
    public async Task<int> ArticleDeleteNotOwner()
    {
        var article = await context.Articles.Include(x => x.Author).FirstOrDefaultAsync(x => x.Slug == "one")
            ?? throw new RestException(HttpStatusCode.NotFound, "article", Constants.NOT_FOUND);
        if (article.Author?.PersonId != 2)
        {
            throw new RestException(HttpStatusCode.Forbidden, "article", "forbidden");
        }
        context.Articles.Remove(article);
        return await context.SaveChangesAsync();
    }

    [HttpPost("ArticleDeleteMissing")]
    public async Task<int> ArticleDeleteMissing()
    {
        var article = await context.Articles.Include(x => x.Author).FirstOrDefaultAsync(x => x.Slug == "none")
            ?? throw new RestException(HttpStatusCode.NotFound, "article", Constants.NOT_FOUND);
        if (article.Author?.PersonId != 1)
        {
            throw new RestException(HttpStatusCode.Forbidden, "article", "forbidden");
        }
        context.Articles.Remove(article);
        return await context.SaveChangesAsync();
    }

    [HttpPost("ArticleDeleteTwice")]
    public async Task<int> ArticleDeleteTwice()
    {
        var article = await context.Articles.Include(x => x.Author).FirstOrDefaultAsync(x => x.Slug == "one")
            ?? throw new RestException(HttpStatusCode.NotFound, "article", Constants.NOT_FOUND);
        if (article.Author?.PersonId != 1)
        {
            throw new RestException(HttpStatusCode.Forbidden, "article", "forbidden");
        }
        context.Articles.Remove(article);
        return await context.SaveChangesAsync();
    }

    [HttpPost("ArticleDeleteLoaded")]
    public async Task<int> ArticleDeleteLoaded()
    {
        var article = await context.Articles.Include(x => x.Author).Include(x => x.Comments).ThenInclude(x => x.Author).Include(x => x.ArticleTags).FirstOrDefaultAsync(x => x.Slug == "one")
            ?? throw new RestException(HttpStatusCode.NotFound, "article", Constants.NOT_FOUND);
        if (article.Author?.PersonId != 1)
        {
            throw new RestException(HttpStatusCode.Forbidden, "article", "forbidden");
        }
        context.Articles.Remove(article);
        return await context.SaveChangesAsync();
    }

    [HttpPost("ArticleDeleteHalfFailed")]
    public async Task<int> ArticleDeleteHalfFailed()
    {
        var article = await context.Articles.Include(x => x.Author).Include(x => x.Comments).ThenInclude(x => x.Author).Include(x => x.ArticleTags).FirstOrDefaultAsync(x => x.Slug == "locked")
            ?? throw new RestException(HttpStatusCode.NotFound, "article", Constants.NOT_FOUND);
        if (article.Author?.PersonId != 1)
        {
            throw new RestException(HttpStatusCode.Forbidden, "article", "forbidden");
        }
        context.Articles.Remove(article);
        return await context.SaveChangesAsync();
    }
}
