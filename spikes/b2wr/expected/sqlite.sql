## Register
INSERT INTO "Persons" ("Bio", "Email", "Phone", "Username") VALUES (@p0, @p1, @p2, @p3) RETURNING "PersonId";  [@p0:String=null, @p1:String, @p2:String, @p3:String]
## RegisterTakenName
INSERT INTO "Persons" ("Bio", "Email", "Phone", "Username") VALUES (@p0, @p1, @p2, @p3) RETURNING "PersonId";  [@p0:String=null, @p1:String, @p2:String, @p3:String]
## RegisterTakenEmail
INSERT INTO "Persons" ("Bio", "Email", "Phone", "Username") VALUES (@p0, @p1, @p2, @p3) RETURNING "PersonId";  [@p0:String=null, @p1:String, @p2:String, @p3:String]
## UnknownUnique
INSERT INTO "Persons" ("Bio", "Email", "Phone", "Username") VALUES (@p0, @p1, @p2, @p3) RETURNING "PersonId";  [@p0:String=null, @p1:String, @p2:String, @p3:String]
-- SqliteException: SQLite Error 19: 'UNIQUE constraint failed: Persons.Phone'.
## HalfFailed
BEGIN Serializable
INSERT INTO "Persons" ("Bio", "Email", "Phone", "Username") VALUES (@p0, @p1, @p2, @p3) RETURNING "PersonId";  [@p0:String=null, @p1:String, @p2:String, @p3:String]
INSERT INTO "Persons" ("Bio", "Email", "Phone", "Username") VALUES (@p0, @p1, @p2, @p3) RETURNING "PersonId";  [@p0:String=null, @p1:String, @p2:String, @p3:String]
## TwoSavesSecondFails
INSERT INTO "Persons" ("Bio", "Email", "Phone", "Username") VALUES (@p0, @p1, @p2, @p3) RETURNING "PersonId";  [@p0:String=null, @p1:String, @p2:String, @p3:String]
INSERT INTO "Persons" ("Bio", "Email", "Phone", "Username") VALUES (@p0, @p1, @p2, @p3) RETURNING "PersonId";  [@p0:String=null, @p1:String, @p2:String, @p3:String]
## TwoSavesInTransaction
BEGIN Serializable
SAVEPOINT
INSERT INTO "Persons" ("Bio", "Email", "Phone", "Username") VALUES (@p0, @p1, @p2, @p3) RETURNING "PersonId";  [@p0:String=null, @p1:String, @p2:String, @p3:String]
RELEASE SAVEPOINT
SAVEPOINT
INSERT INTO "Persons" ("Bio", "Email", "Phone", "Username") VALUES (@p0, @p1, @p2, @p3) RETURNING "PersonId";  [@p0:String=null, @p1:String, @p2:String, @p3:String]
ROLLBACK TO SAVEPOINT
RELEASE SAVEPOINT
## TwoSavesBothWork
INSERT INTO "Tags" ("TagId") VALUES (@p0);  [@p0:String]
INSERT INTO "Persons" ("Bio", "Email", "Phone", "Username") VALUES (@p0, @p1, @p2, @p3) RETURNING "PersonId";  [@p0:String=null, @p1:String, @p2:String, @p3:String]
## UpdateUser
SELECT "p"."PersonId", "p"."Bio", "p"."Email", "p"."Phone", "p"."Username" FROM "Persons" AS "p" WHERE "p"."PersonId" = 2 LIMIT 1  []
UPDATE "Persons" SET "Bio" = @p0 WHERE "PersonId" = @p1 RETURNING 1;  [@p1:Int32, @p0:String]
## UpdateUserTakenName
SELECT "p"."PersonId", "p"."Bio", "p"."Email", "p"."Phone", "p"."Username" FROM "Persons" AS "p" WHERE "p"."PersonId" = 2 LIMIT 1  []
UPDATE "Persons" SET "Username" = @p0 WHERE "PersonId" = @p1 RETURNING 1;  [@p1:Int32, @p0:String]
## UpdateUserMissing
SELECT "p"."PersonId", "p"."Bio", "p"."Email", "p"."Phone", "p"."Username" FROM "Persons" AS "p" WHERE "p"."PersonId" = 99 LIMIT 1  []
## FavoriteAdd
INSERT INTO "ArticleFavorites" ("ArticleId", "PersonId") VALUES (@p0, @p1);  [@p0:Int32, @p1:Int32]
## FavoriteDuplicate
INSERT INTO "ArticleFavorites" ("ArticleId", "PersonId") VALUES (@p0, @p1);  [@p0:Int32, @p1:Int32]
-- SqliteException: SQLite Error 19: 'UNIQUE constraint failed: ArticleFavorites.ArticleId, ArticleFavorites.PersonId'.
## FavoriteHandler
SELECT "a"."ArticleId", "a"."AuthorPersonId", "a"."Slug", "a"."Title" FROM "Articles" AS "a" WHERE "a"."Slug" = 'two' LIMIT 1  []
SELECT "a"."ArticleId", "a"."PersonId" FROM "ArticleFavorites" AS "a" WHERE "a"."ArticleId" = @article_ArticleId AND "a"."PersonId" = 2 LIMIT 1  [@article_ArticleId:Int32]
INSERT INTO "ArticleFavorites" ("ArticleId", "PersonId") VALUES (@p0, @p1);  [@p0:Int32, @p1:Int32]
## FavoriteRemove
SELECT "a"."ArticleId", "a"."PersonId" FROM "ArticleFavorites" AS "a" WHERE "a"."ArticleId" = 1 AND "a"."PersonId" = 2 LIMIT 1  []
DELETE FROM "ArticleFavorites" WHERE "ArticleId" = @p0 AND "PersonId" = @p1 RETURNING 1;  [@p0:Int32, @p1:Int32]
## FollowAdd
INSERT INTO "FollowedPeople" ("ObserverId", "TargetId") VALUES (@p0, @p1);  [@p0:Int32, @p1:Int32]
## FollowRemove
SELECT "f"."ObserverId", "f"."TargetId" FROM "FollowedPeople" AS "f" WHERE "f"."ObserverId" = 2 AND "f"."TargetId" = 1 LIMIT 1  []
DELETE FROM "FollowedPeople" WHERE "ObserverId" = @p0 AND "TargetId" = @p1 RETURNING 1;  [@p0:Int32, @p1:Int32]
## CommentOnMissingArticle
INSERT INTO "Comments" ("ArticleId", "AuthorId", "Body", "CreatedAt") VALUES (@p0, @p1, @p2, @p3) RETURNING "CommentId";  [@p0:Int32, @p1:Int32, @p2:String, @p3:DateTime]
-- SqliteException: SQLite Error 19: 'FOREIGN KEY constraint failed'.
## CommentAdd
INSERT INTO "Comments" ("ArticleId", "AuthorId", "Body", "CreatedAt") VALUES (@p0, @p1, @p2, @p3) RETURNING "CommentId";  [@p0:Int32, @p1:Int32, @p2:String, @p3:DateTime]
## CommentAddByNavigation
SELECT "a0"."ArticleId", "a0"."AuthorPersonId", "a0"."Slug", "a0"."Title", "c"."CommentId", "c"."ArticleId", "c"."AuthorId", "c"."Body", "c"."CreatedAt" FROM ( SELECT "a"."ArticleId", "a"."AuthorPersonId", "a"."Slug", "a"."Title" FROM "Articles" AS "a" WHERE "a"."Slug" = 'one' LIMIT 1 ) AS "a0" LEFT JOIN "Comments" AS "c" ON "a0"."ArticleId" = "c"."ArticleId" ORDER BY "a0"."ArticleId"  []
SELECT "p"."PersonId", "p"."Bio", "p"."Email", "p"."Phone", "p"."Username" FROM "Persons" AS "p" WHERE "p"."PersonId" = 2 LIMIT 1  []
INSERT INTO "Comments" ("ArticleId", "AuthorId", "Body", "CreatedAt") VALUES (@p0, @p1, @p2, @p3) RETURNING "CommentId";  [@p0:Int32, @p1:Int32, @p2:String, @p3:DateTime]
## ArticleCreate
SELECT "p"."PersonId", "p"."Bio", "p"."Email", "p"."Phone", "p"."Username" FROM "Persons" AS "p" WHERE "p"."PersonId" = 2 LIMIT 1  []
INSERT INTO "Articles" ("AuthorPersonId", "Slug", "Title") VALUES (@p0, @p1, @p2) RETURNING "ArticleId";  [@p0:Int32, @p1:String, @p2:String]
## ArticleDelete
SELECT "a"."ArticleId", "a"."AuthorPersonId", "a"."Slug", "a"."Title", "p"."PersonId", "p"."Bio", "p"."Email", "p"."Phone", "p"."Username" FROM "Articles" AS "a" LEFT JOIN "Persons" AS "p" ON "a"."AuthorPersonId" = "p"."PersonId" WHERE "a"."Slug" = 'one' LIMIT 1  []
DELETE FROM "Articles" WHERE "ArticleId" = @p0 RETURNING 1;  [@p0:Int32]
## UpdateUserOrThrow
SELECT "p"."PersonId", "p"."Bio", "p"."Email", "p"."Phone", "p"."Username" FROM "Persons" AS "p" WHERE "p"."PersonId" = 2 LIMIT 1  []
UPDATE "Persons" SET "Bio" = @p0 WHERE "PersonId" = @p1 RETURNING 1;  [@p1:Int32, @p0:String]
## UpdateUserOrThrowMissing
SELECT "p"."PersonId", "p"."Bio", "p"."Email", "p"."Phone", "p"."Username" FROM "Persons" AS "p" WHERE "p"."PersonId" = 99 LIMIT 1  []
## CommentDelete
SELECT "a0"."ArticleId", "a0"."AuthorPersonId", "a0"."Slug", "a0"."Title", "s"."CommentId", "s"."ArticleId", "s"."AuthorId", "s"."Body", "s"."CreatedAt", "s"."PersonId", "s"."Bio", "s"."Email", "s"."Phone", "s"."Username" FROM ( SELECT "a"."ArticleId", "a"."AuthorPersonId", "a"."Slug", "a"."Title" FROM "Articles" AS "a" WHERE "a"."Slug" = 'one' LIMIT 1 ) AS "a0" LEFT JOIN ( SELECT "c"."CommentId", "c"."ArticleId", "c"."AuthorId", "c"."Body", "c"."CreatedAt", "p"."PersonId", "p"."Bio", "p"."Email", "p"."Phone", "p"."Username" FROM "Comments" AS "c" INNER JOIN "Persons" AS "p" ON "c"."AuthorId" = "p"."PersonId" ) AS "s" ON "a0"."ArticleId" = "s"."ArticleId" ORDER BY "a0"."ArticleId", "s"."CommentId"  []
DELETE FROM "Comments" WHERE "CommentId" = @p0 RETURNING 1;  [@p0:Int32]
## CommentDeleteNotOwner
SELECT "a0"."ArticleId", "a0"."AuthorPersonId", "a0"."Slug", "a0"."Title", "s"."CommentId", "s"."ArticleId", "s"."AuthorId", "s"."Body", "s"."CreatedAt", "s"."PersonId", "s"."Bio", "s"."Email", "s"."Phone", "s"."Username" FROM ( SELECT "a"."ArticleId", "a"."AuthorPersonId", "a"."Slug", "a"."Title" FROM "Articles" AS "a" WHERE "a"."Slug" = 'one' LIMIT 1 ) AS "a0" LEFT JOIN ( SELECT "c"."CommentId", "c"."ArticleId", "c"."AuthorId", "c"."Body", "c"."CreatedAt", "p"."PersonId", "p"."Bio", "p"."Email", "p"."Phone", "p"."Username" FROM "Comments" AS "c" INNER JOIN "Persons" AS "p" ON "c"."AuthorId" = "p"."PersonId" ) AS "s" ON "a0"."ArticleId" = "s"."ArticleId" ORDER BY "a0"."ArticleId", "s"."CommentId"  []
## CommentDeleteMissing
SELECT "a0"."ArticleId", "a0"."AuthorPersonId", "a0"."Slug", "a0"."Title", "s"."CommentId", "s"."ArticleId", "s"."AuthorId", "s"."Body", "s"."CreatedAt", "s"."PersonId", "s"."Bio", "s"."Email", "s"."Phone", "s"."Username" FROM ( SELECT "a"."ArticleId", "a"."AuthorPersonId", "a"."Slug", "a"."Title" FROM "Articles" AS "a" WHERE "a"."Slug" = 'one' LIMIT 1 ) AS "a0" LEFT JOIN ( SELECT "c"."CommentId", "c"."ArticleId", "c"."AuthorId", "c"."Body", "c"."CreatedAt", "p"."PersonId", "p"."Bio", "p"."Email", "p"."Phone", "p"."Username" FROM "Comments" AS "c" INNER JOIN "Persons" AS "p" ON "c"."AuthorId" = "p"."PersonId" ) AS "s" ON "a0"."ArticleId" = "s"."ArticleId" ORDER BY "a0"."ArticleId", "s"."CommentId"  []
## CommentDeleteNoArticle
SELECT "a0"."ArticleId", "a0"."AuthorPersonId", "a0"."Slug", "a0"."Title", "s"."CommentId", "s"."ArticleId", "s"."AuthorId", "s"."Body", "s"."CreatedAt", "s"."PersonId", "s"."Bio", "s"."Email", "s"."Phone", "s"."Username" FROM ( SELECT "a"."ArticleId", "a"."AuthorPersonId", "a"."Slug", "a"."Title" FROM "Articles" AS "a" WHERE "a"."Slug" = 'none' LIMIT 1 ) AS "a0" LEFT JOIN ( SELECT "c"."CommentId", "c"."ArticleId", "c"."AuthorId", "c"."Body", "c"."CreatedAt", "p"."PersonId", "p"."Bio", "p"."Email", "p"."Phone", "p"."Username" FROM "Comments" AS "c" INNER JOIN "Persons" AS "p" ON "c"."AuthorId" = "p"."PersonId" ) AS "s" ON "a0"."ArticleId" = "s"."ArticleId" ORDER BY "a0"."ArticleId", "s"."CommentId"  []
## CommentDeleteTwice
SELECT "a0"."ArticleId", "a0"."AuthorPersonId", "a0"."Slug", "a0"."Title", "s"."CommentId", "s"."ArticleId", "s"."AuthorId", "s"."Body", "s"."CreatedAt", "s"."PersonId", "s"."Bio", "s"."Email", "s"."Phone", "s"."Username" FROM ( SELECT "a"."ArticleId", "a"."AuthorPersonId", "a"."Slug", "a"."Title" FROM "Articles" AS "a" WHERE "a"."Slug" = 'one' LIMIT 1 ) AS "a0" LEFT JOIN ( SELECT "c"."CommentId", "c"."ArticleId", "c"."AuthorId", "c"."Body", "c"."CreatedAt", "p"."PersonId", "p"."Bio", "p"."Email", "p"."Phone", "p"."Username" FROM "Comments" AS "c" INNER JOIN "Persons" AS "p" ON "c"."AuthorId" = "p"."PersonId" ) AS "s" ON "a0"."ArticleId" = "s"."ArticleId" ORDER BY "a0"."ArticleId", "s"."CommentId"  []
DELETE FROM "Comments" WHERE "CommentId" = @p0 RETURNING 1;  [@p0:Int32]
SELECT "a0"."ArticleId", "a0"."AuthorPersonId", "a0"."Slug", "a0"."Title", "s"."CommentId", "s"."ArticleId", "s"."AuthorId", "s"."Body", "s"."CreatedAt", "s"."PersonId", "s"."Bio", "s"."Email", "s"."Phone", "s"."Username" FROM ( SELECT "a"."ArticleId", "a"."AuthorPersonId", "a"."Slug", "a"."Title" FROM "Articles" AS "a" WHERE "a"."Slug" = 'one' LIMIT 1 ) AS "a0" LEFT JOIN ( SELECT "c"."CommentId", "c"."ArticleId", "c"."AuthorId", "c"."Body", "c"."CreatedAt", "p"."PersonId", "p"."Bio", "p"."Email", "p"."Phone", "p"."Username" FROM "Comments" AS "c" INNER JOIN "Persons" AS "p" ON "c"."AuthorId" = "p"."PersonId" ) AS "s" ON "a0"."ArticleId" = "s"."ArticleId" ORDER BY "a0"."ArticleId", "s"."CommentId"  []
## ArticleDeleteNotOwner
SELECT "a"."ArticleId", "a"."AuthorPersonId", "a"."Slug", "a"."Title", "p"."PersonId", "p"."Bio", "p"."Email", "p"."Phone", "p"."Username" FROM "Articles" AS "a" LEFT JOIN "Persons" AS "p" ON "a"."AuthorPersonId" = "p"."PersonId" WHERE "a"."Slug" = 'one' LIMIT 1  []
## ArticleDeleteMissing
SELECT "a"."ArticleId", "a"."AuthorPersonId", "a"."Slug", "a"."Title", "p"."PersonId", "p"."Bio", "p"."Email", "p"."Phone", "p"."Username" FROM "Articles" AS "a" LEFT JOIN "Persons" AS "p" ON "a"."AuthorPersonId" = "p"."PersonId" WHERE "a"."Slug" = 'none' LIMIT 1  []
## ArticleDeleteTwice
SELECT "a"."ArticleId", "a"."AuthorPersonId", "a"."Slug", "a"."Title", "p"."PersonId", "p"."Bio", "p"."Email", "p"."Phone", "p"."Username" FROM "Articles" AS "a" LEFT JOIN "Persons" AS "p" ON "a"."AuthorPersonId" = "p"."PersonId" WHERE "a"."Slug" = 'one' LIMIT 1  []
DELETE FROM "Articles" WHERE "ArticleId" = @p0 RETURNING 1;  [@p0:Int32]
SELECT "a"."ArticleId", "a"."AuthorPersonId", "a"."Slug", "a"."Title", "p"."PersonId", "p"."Bio", "p"."Email", "p"."Phone", "p"."Username" FROM "Articles" AS "a" LEFT JOIN "Persons" AS "p" ON "a"."AuthorPersonId" = "p"."PersonId" WHERE "a"."Slug" = 'one' LIMIT 1  []
## ArticleDeleteLoaded
SELECT "s"."ArticleId", "s"."AuthorPersonId", "s"."Slug", "s"."Title", "s"."PersonId", "s"."Bio", "s"."Email", "s"."Phone", "s"."Username", "s0"."CommentId", "s0"."ArticleId", "s0"."AuthorId", "s0"."Body", "s0"."CreatedAt", "s0"."PersonId", "s0"."Bio", "s0"."Email", "s0"."Phone", "s0"."Username", "a0"."ArticleId", "a0"."TagId" FROM ( SELECT "a"."ArticleId", "a"."AuthorPersonId", "a"."Slug", "a"."Title", "p"."PersonId", "p"."Bio", "p"."Email", "p"."Phone", "p"."Username" FROM "Articles" AS "a" LEFT JOIN "Persons" AS "p" ON "a"."AuthorPersonId" = "p"."PersonId" WHERE "a"."Slug" = 'one' LIMIT 1 ) AS "s" LEFT JOIN ( SELECT "c"."CommentId", "c"."ArticleId", "c"."AuthorId", "c"."Body", "c"."CreatedAt", "p0"."PersonId", "p0"."Bio", "p0"."Email", "p0"."Phone", "p0"."Username" FROM "Comments" AS "c" INNER JOIN "Persons" AS "p0" ON "c"."AuthorId" = "p0"."PersonId" ) AS "s0" ON "s"."ArticleId" = "s0"."ArticleId" LEFT JOIN "ArticleTags" AS "a0" ON "s"."ArticleId" = "a0"."ArticleId" ORDER BY "s"."ArticleId", "s"."PersonId", "s0"."CommentId", "s0"."PersonId", "a0"."ArticleId"  []
BEGIN Serializable
DELETE FROM "ArticleTags" WHERE "ArticleId" = @p0 AND "TagId" = @p1 RETURNING 1;  [@p0:Int32, @p1:String]
DELETE FROM "Comments" WHERE "CommentId" = @p0 RETURNING 1;  [@p0:Int32]
DELETE FROM "Comments" WHERE "CommentId" = @p0 RETURNING 1;  [@p0:Int32]
DELETE FROM "Articles" WHERE "ArticleId" = @p0 RETURNING 1;  [@p0:Int32]
COMMIT
## ArticleDeleteHalfFailed
SELECT "s"."ArticleId", "s"."AuthorPersonId", "s"."Slug", "s"."Title", "s"."PersonId", "s"."Bio", "s"."Email", "s"."Phone", "s"."Username", "s0"."CommentId", "s0"."ArticleId", "s0"."AuthorId", "s0"."Body", "s0"."CreatedAt", "s0"."PersonId", "s0"."Bio", "s0"."Email", "s0"."Phone", "s0"."Username", "a0"."ArticleId", "a0"."TagId" FROM ( SELECT "a"."ArticleId", "a"."AuthorPersonId", "a"."Slug", "a"."Title", "p"."PersonId", "p"."Bio", "p"."Email", "p"."Phone", "p"."Username" FROM "Articles" AS "a" LEFT JOIN "Persons" AS "p" ON "a"."AuthorPersonId" = "p"."PersonId" WHERE "a"."Slug" = 'locked' LIMIT 1 ) AS "s" LEFT JOIN ( SELECT "c"."CommentId", "c"."ArticleId", "c"."AuthorId", "c"."Body", "c"."CreatedAt", "p0"."PersonId", "p0"."Bio", "p0"."Email", "p0"."Phone", "p0"."Username" FROM "Comments" AS "c" INNER JOIN "Persons" AS "p0" ON "c"."AuthorId" = "p0"."PersonId" ) AS "s0" ON "s"."ArticleId" = "s0"."ArticleId" LEFT JOIN "ArticleTags" AS "a0" ON "s"."ArticleId" = "a0"."ArticleId" ORDER BY "s"."ArticleId", "s"."PersonId", "s0"."CommentId", "s0"."PersonId", "a0"."ArticleId"  []
BEGIN Serializable
DELETE FROM "ArticleTags" WHERE "ArticleId" = @p0 AND "TagId" = @p1 RETURNING 1;  [@p0:Int32, @p1:String]
DELETE FROM "Comments" WHERE "CommentId" = @p0 RETURNING 1;  [@p0:Int32]
DELETE FROM "Articles" WHERE "ArticleId" = @p0 RETURNING 1;  [@p0:Int32]
-- SqliteException: SQLite Error 19: 'locked'.
