-- q01 lookup by key
SELECT "a"."ArticleId", "a"."AuthorPersonId", "a"."Body", "a"."CreatedAt", "a"."Description", "a"."Slug", "a"."Title", "a"."UpdatedAt"
FROM "Articles" AS "a"
WHERE "a"."Slug" = 'post-2'
LIMIT 1
-- q01 lookup by key
SELECT "p"."PersonId", "p"."Bio", "p"."Email", "p"."Hash", "p"."Image", "p"."Salt", "p"."Username"
FROM "Persons" AS "p"
WHERE "p"."PersonId" = @p
LIMIT 1
-- q01 lookup by key
SELECT "s"."SampleId", "s"."Active", "s"."Amount", "s"."Code", "s"."Extra", "s"."Kind", "s"."Legacy", "s"."LongText", "s"."Note", "s"."Precise", "s"."Ref", "s"."Title", "s"."Zoned"
FROM "Samples" AS "s"
WHERE "s"."SampleId" = @key
LIMIT 1
-- q01 lookup by key
SELECT "s"."SampleId", "s"."Active", "s"."Amount", "s"."Code", "s"."Extra", "s"."Kind", "s"."Legacy", "s"."LongText", "s"."Note", "s"."Precise", "s"."Ref", "s"."Title", "s"."Zoned"
FROM "Samples" AS "s"
WHERE "s"."SampleId" = @key
LIMIT 1
-- q01 lookup by key
SELECT "s"."SampleId", "s"."Active", "s"."Amount", "s"."Code", "s"."Extra", "s"."Kind", "s"."Legacy", "s"."LongText", "s"."Note", "s"."Precise", "s"."Ref", "s"."Title", "s"."Zoned"
FROM "Samples" AS "s"
WHERE "s"."SampleId" = @key
LIMIT 1
-- q02 list filter order page
SELECT COUNT(*)
FROM "Articles" AS "a"
-- q02 list filter order page
SELECT "a0"."Slug", "a0"."Title", "a0"."Description", "a0"."CreatedAt", "a0"."ArticleId", "p"."PersonId", "a1"."TagId", "a1"."ArticleId", (
    SELECT COUNT(*)
    FROM "ArticleFavorites" AS "a2"
    WHERE "a0"."ArticleId" = "a2"."ArticleId"), EXISTS (
    SELECT 1
    FROM "ArticleFavorites" AS "a3"
    WHERE "a0"."ArticleId" = "a3"."ArticleId" AND "a3"."PersonId" = @me), "p"."Username", "p"."PersonId" IS NOT NULL AND EXISTS (
    SELECT 1
    FROM "FollowedPeople" AS "f"
    WHERE "f"."ObserverId" = @me AND "f"."TargetId" = "p"."PersonId")
FROM (
    SELECT "a"."ArticleId", "a"."AuthorPersonId", "a"."CreatedAt", "a"."Description", "a"."Slug", "a"."Title"
    FROM "Articles" AS "a"
    ORDER BY "a"."CreatedAt" DESC, "a"."ArticleId" DESC
    LIMIT @p1 OFFSET @p
) AS "a0"
LEFT JOIN "Persons" AS "p" ON "a0"."AuthorPersonId" = "p"."PersonId"
LEFT JOIN "ArticleTags" AS "a1" ON "a0"."ArticleId" = "a1"."ArticleId"
ORDER BY "a0"."CreatedAt" DESC, "a0"."ArticleId" DESC, "p"."PersonId", "a1"."ArticleId"
-- q02 list filter order page
SELECT COUNT(*)
FROM "Articles" AS "a"
WHERE EXISTS (
    SELECT 1
    FROM "ArticleTags" AS "a0"
    WHERE "a"."ArticleId" = "a0"."ArticleId" AND "a0"."TagId" = @tag)
-- q02 list filter order page
SELECT "a1"."Slug", "a1"."Title", "a1"."Description", "a1"."CreatedAt", "a1"."ArticleId", "p"."PersonId", "a2"."TagId", "a2"."ArticleId", (
    SELECT COUNT(*)
    FROM "ArticleFavorites" AS "a3"
    WHERE "a1"."ArticleId" = "a3"."ArticleId"), EXISTS (
    SELECT 1
    FROM "ArticleFavorites" AS "a4"
    WHERE "a1"."ArticleId" = "a4"."ArticleId" AND "a4"."PersonId" = @me), "p"."Username", "p"."PersonId" IS NOT NULL AND EXISTS (
    SELECT 1
    FROM "FollowedPeople" AS "f"
    WHERE "f"."ObserverId" = @me AND "f"."TargetId" = "p"."PersonId")
FROM (
    SELECT "a"."ArticleId", "a"."AuthorPersonId", "a"."CreatedAt", "a"."Description", "a"."Slug", "a"."Title"
    FROM "Articles" AS "a"
    WHERE EXISTS (
        SELECT 1
        FROM "ArticleTags" AS "a0"
        WHERE "a"."ArticleId" = "a0"."ArticleId" AND "a0"."TagId" = @tag)
    ORDER BY "a"."CreatedAt" DESC, "a"."ArticleId" DESC
    LIMIT @p2 OFFSET @p
) AS "a1"
LEFT JOIN "Persons" AS "p" ON "a1"."AuthorPersonId" = "p"."PersonId"
LEFT JOIN "ArticleTags" AS "a2" ON "a1"."ArticleId" = "a2"."ArticleId"
ORDER BY "a1"."CreatedAt" DESC, "a1"."ArticleId" DESC, "p"."PersonId", "a2"."ArticleId"
-- q02 list filter order page
SELECT COUNT(*)
FROM "Articles" AS "a"
LEFT JOIN "Persons" AS "p" ON "a"."AuthorPersonId" = "p"."PersonId"
WHERE "p"."PersonId" IS NOT NULL AND "p"."Username" = @author AND EXISTS (
    SELECT 1
    FROM "ArticleFavorites" AS "a0"
    INNER JOIN "Persons" AS "p0" ON "a0"."PersonId" = "p0"."PersonId"
    WHERE "a"."ArticleId" = "a0"."ArticleId" AND "p0"."Username" = @favorited)
-- q02 list filter order page
SELECT "s"."Slug", "s"."Title", "s"."Description", "s"."CreatedAt", "s"."ArticleId", "s"."PersonId", "a1"."TagId", "a1"."ArticleId", "s"."c", "s"."c0", "s"."Username", "s"."c1"
FROM (
    SELECT "a"."Slug", "a"."Title", "a"."Description", "a"."CreatedAt", (
        SELECT COUNT(*)
        FROM "ArticleFavorites" AS "a2"
        WHERE "a"."ArticleId" = "a2"."ArticleId") AS "c", EXISTS (
        SELECT 1
        FROM "ArticleFavorites" AS "a3"
        WHERE "a"."ArticleId" = "a3"."ArticleId" AND "a3"."PersonId" = @me) AS "c0", "p"."Username", "p"."PersonId" IS NOT NULL AND EXISTS (
        SELECT 1
        FROM "FollowedPeople" AS "f"
        WHERE "f"."ObserverId" = @me AND "f"."TargetId" = "p"."PersonId") AS "c1", "a"."ArticleId", "p"."PersonId"
    FROM "Articles" AS "a"
    LEFT JOIN "Persons" AS "p" ON "a"."AuthorPersonId" = "p"."PersonId"
    WHERE "p"."PersonId" IS NOT NULL AND "p"."Username" = @author AND EXISTS (
        SELECT 1
        FROM "ArticleFavorites" AS "a0"
        INNER JOIN "Persons" AS "p0" ON "a0"."PersonId" = "p0"."PersonId"
        WHERE "a"."ArticleId" = "a0"."ArticleId" AND "p0"."Username" = @favorited)
    ORDER BY "a"."CreatedAt" DESC, "a"."ArticleId" DESC
    LIMIT @p3 OFFSET @p
) AS "s"
LEFT JOIN "ArticleTags" AS "a1" ON "s"."ArticleId" = "a1"."ArticleId"
ORDER BY "s"."CreatedAt" DESC, "s"."ArticleId" DESC, "s"."PersonId", "a1"."ArticleId"
-- q02 list filter order page
SELECT COUNT(*)
FROM "Articles" AS "a"
LEFT JOIN "Persons" AS "p" ON "a"."AuthorPersonId" = "p"."PersonId"
WHERE "p"."PersonId" IS NOT NULL AND "p"."Username" = @author
-- q02 list filter order page
SELECT "s"."Slug", "s"."Title", "s"."Description", "s"."CreatedAt", "s"."ArticleId", "s"."PersonId", "a0"."TagId", "a0"."ArticleId", "s"."c", "s"."c0", "s"."Username", "s"."c1"
FROM (
    SELECT "a"."Slug", "a"."Title", "a"."Description", "a"."CreatedAt", (
        SELECT COUNT(*)
        FROM "ArticleFavorites" AS "a1"
        WHERE "a"."ArticleId" = "a1"."ArticleId") AS "c", EXISTS (
        SELECT 1
        FROM "ArticleFavorites" AS "a2"
        WHERE "a"."ArticleId" = "a2"."ArticleId" AND "a2"."PersonId" = @me) AS "c0", "p"."Username", "p"."PersonId" IS NOT NULL AND EXISTS (
        SELECT 1
        FROM "FollowedPeople" AS "f"
        WHERE "f"."ObserverId" = @me AND "f"."TargetId" = "p"."PersonId") AS "c1", "a"."ArticleId", "p"."PersonId"
    FROM "Articles" AS "a"
    LEFT JOIN "Persons" AS "p" ON "a"."AuthorPersonId" = "p"."PersonId"
    WHERE "p"."PersonId" IS NOT NULL AND "p"."Username" = @author
    ORDER BY "a"."CreatedAt" DESC, "a"."ArticleId" DESC
    LIMIT @p2 OFFSET @p
) AS "s"
LEFT JOIN "ArticleTags" AS "a0" ON "s"."ArticleId" = "a0"."ArticleId"
ORDER BY "s"."CreatedAt" DESC, "s"."ArticleId" DESC, "s"."PersonId", "a0"."ArticleId"
-- q02 list filter order page
SELECT "s"."SampleId", "s"."Active", "s"."Amount", "s"."Code", "s"."Extra", "s"."Kind", "s"."Legacy", "s"."LongText", "s"."Note", "s"."Precise", "s"."Ref", "s"."Title", "s"."Zoned"
FROM "Samples" AS "s"
WHERE ef_compare("s"."Amount", @min) > 0
ORDER BY "s"."Amount" COLLATE EF_DECIMAL DESC
-- q03 two level include
SELECT "a0"."ArticleId", "a0"."AuthorPersonId", "a0"."Body", "a0"."CreatedAt", "a0"."Description", "a0"."Slug", "a0"."Title", "a0"."UpdatedAt", "s"."CommentId", "s"."ArticleId", "s"."AuthorId", "s"."Body", "s"."CreatedAt", "s"."UpdatedAt", "s"."PersonId", "s"."Bio", "s"."Email", "s"."Hash", "s"."Image", "s"."Salt", "s"."Username"
FROM (
    SELECT "a"."ArticleId", "a"."AuthorPersonId", "a"."Body", "a"."CreatedAt", "a"."Description", "a"."Slug", "a"."Title", "a"."UpdatedAt"
    FROM "Articles" AS "a"
    WHERE "a"."Slug" = 'post-1'
    LIMIT 1
) AS "a0"
LEFT JOIN (
    SELECT "c"."CommentId", "c"."ArticleId", "c"."AuthorId", "c"."Body", "c"."CreatedAt", "c"."UpdatedAt", "p"."PersonId", "p"."Bio", "p"."Email", "p"."Hash", "p"."Image", "p"."Salt", "p"."Username"
    FROM "Comments" AS "c"
    INNER JOIN "Persons" AS "p" ON "c"."AuthorId" = "p"."PersonId"
) AS "s" ON "a0"."ArticleId" = "s"."ArticleId"
ORDER BY "a0"."ArticleId", "s"."CommentId"
-- q03 two level include
SELECT "s"."ArticleId", "s"."AuthorPersonId", "s"."Body", "s"."CreatedAt", "s"."Description", "s"."Slug", "s"."Title", "s"."UpdatedAt", "s"."PersonId", "s"."Bio", "s"."Email", "s"."Hash", "s"."Image", "s"."Salt", "s"."Username", "a0"."ArticleId", "a0"."PersonId", "a1"."ArticleId", "a1"."TagId"
FROM (
    SELECT "a"."ArticleId", "a"."AuthorPersonId", "a"."Body", "a"."CreatedAt", "a"."Description", "a"."Slug", "a"."Title", "a"."UpdatedAt", "p"."PersonId", "p"."Bio", "p"."Email", "p"."Hash", "p"."Image", "p"."Salt", "p"."Username"
    FROM "Articles" AS "a"
    LEFT JOIN "Persons" AS "p" ON "a"."AuthorPersonId" = "p"."PersonId"
    WHERE "a"."Slug" = 'post-1'
    LIMIT 1
) AS "s"
LEFT JOIN "ArticleFavorites" AS "a0" ON "s"."ArticleId" = "a0"."ArticleId"
LEFT JOIN "ArticleTags" AS "a1" ON "s"."ArticleId" = "a1"."ArticleId"
ORDER BY "s"."ArticleId", "s"."PersonId", "a0"."ArticleId", "a0"."PersonId", "a1"."ArticleId"
-- q04 count
SELECT COUNT(*)
FROM "Articles" AS "a"
LEFT JOIN "Persons" AS "p" ON "a"."AuthorPersonId" = "p"."PersonId"
WHERE "p"."PersonId" IS NOT NULL AND EXISTS (
    SELECT 1
    FROM "FollowedPeople" AS "f"
    WHERE "f"."ObserverId" = @me AND "f"."TargetId" = "p"."PersonId")
-- q04 count
SELECT COUNT(*)
FROM "Articles" AS "a"
-- q04 count
SELECT EXISTS (
    SELECT 1
    FROM "Articles" AS "a"
    WHERE "a"."Slug" = 'post-1')
-- q04 count
SELECT EXISTS (
    SELECT 1
    FROM "Articles" AS "a"
    WHERE "a"."Slug" = 'nope')
-- q05 insert returning id
INSERT INTO "Samples" ("Active", "Amount", "Code", "Extra", "Kind", "Legacy", "LongText", "Note", "Precise", "Ref", "Title", "Zoned")
VALUES (@p0, @p1, @p2, @p3, @p4, @p5, @p6, @p7, @p8, @p9, @p10, @p11)
RETURNING "SampleId";

-- q05 insert returning id
SELECT "s"."SampleId", "s"."Active", "s"."Amount", "s"."Code", "s"."Extra", "s"."Kind", "s"."Legacy", "s"."LongText", "s"."Note", "s"."Precise", "s"."Ref", "s"."Title", "s"."Zoned"
FROM "Samples" AS "s"
WHERE "s"."SampleId" = @s_SampleId
LIMIT 1
-- q05 insert returning id
SELECT "p"."PersonId", "p"."Bio", "p"."Email", "p"."Hash", "p"."Image", "p"."Salt", "p"."Username"
FROM "Persons" AS "p"
WHERE "p"."PersonId" = 1
LIMIT 1
-- q05 insert returning id
SELECT "t"."TagId"
FROM "Tags" AS "t"
WHERE "t"."TagId" = @p
LIMIT 1
-- q05 insert returning id
INSERT INTO "Articles" ("AuthorPersonId", "Body", "CreatedAt", "Description", "Slug", "Title", "UpdatedAt")
VALUES (@p0, @p1, @p2, @p3, @p4, @p5, @p6)
RETURNING "ArticleId";

-- q05 insert returning id
INSERT INTO "Tags" ("TagId")
VALUES (@p0);

-- q05 insert returning id
INSERT INTO "ArticleTags" ("ArticleId", "TagId")
VALUES (@p1, @p2);

-- q05 insert returning id
INSERT INTO "ArticleTags" ("ArticleId", "TagId")
VALUES (@p0, @p1);

-- q06 update changed columns
SELECT "p"."PersonId", "p"."Bio", "p"."Email", "p"."Hash", "p"."Image", "p"."Salt", "p"."Username"
FROM "Persons" AS "p"
WHERE "p"."PersonId" = 2
LIMIT 1
-- q06 update changed columns
SELECT "p"."PersonId", "p"."Bio", "p"."Email", "p"."Hash", "p"."Image", "p"."Salt", "p"."Username"
FROM "Persons" AS "p"
WHERE "p"."PersonId" = 2
LIMIT 1
-- q06 update changed columns
UPDATE "Persons" SET "Image" = @p0
WHERE "PersonId" = @p1
RETURNING 1;

-- q06 update changed columns
UPDATE "Persons" SET "Bio" = @p0
WHERE "PersonId" = @p1
RETURNING 1;

-- q06 update changed columns
SELECT "s"."SampleId", "s"."Active", "s"."Amount", "s"."Code", "s"."Extra", "s"."Kind", "s"."Legacy", "s"."LongText", "s"."Note", "s"."Precise", "s"."Ref", "s"."Title", "s"."Zoned"
FROM "Samples" AS "s"
WHERE "s"."SampleId" = 3
LIMIT 1
-- q06 update changed columns
UPDATE "Samples" SET "Active" = @p0, "Amount" = @p1, "Note" = @p2
WHERE "SampleId" = @p3
RETURNING 1;

-- q07 delete with children
SELECT "a"."ArticleId", "a"."AuthorPersonId", "a"."Body", "a"."CreatedAt", "a"."Description", "a"."Slug", "a"."Title", "a"."UpdatedAt", "p"."PersonId", "p"."Bio", "p"."Email", "p"."Hash", "p"."Image", "p"."Salt", "p"."Username"
FROM "Articles" AS "a"
LEFT JOIN "Persons" AS "p" ON "a"."AuthorPersonId" = "p"."PersonId"
WHERE "a"."Slug" = 'post-1'
LIMIT 1
-- q07 delete with children
DELETE FROM "Articles"
WHERE "ArticleId" = @p0
RETURNING 1;

-- q07 delete with children
SELECT COUNT(*)
FROM "Comments" AS "c"
-- q07 delete with children
SELECT COUNT(*)
FROM "ArticleTags" AS "a"
-- q07 delete with children
SELECT COUNT(*)
FROM "ArticleFavorites" AS "a"
-- q08 transaction rollback
INSERT INTO "Persons" ("Bio", "Email", "Hash", "Image", "Salt", "Username")
VALUES (@p0, @p1, @p2, @p3, @p4, @p5)
RETURNING "PersonId";

-- q08 transaction rollback
SELECT COUNT(*)
FROM "Persons" AS "p"
-- q08 transaction rollback
SELECT COUNT(*)
FROM "Persons" AS "p"
-- q08 transaction rollback
SELECT "a0"."ArticleId", "a0"."AuthorPersonId", "a0"."Body", "a0"."CreatedAt", "a0"."Description", "a0"."Slug", "a0"."Title", "a0"."UpdatedAt", "c"."CommentId", "c"."ArticleId", "c"."AuthorId", "c"."Body", "c"."CreatedAt", "c"."UpdatedAt"
FROM (
    SELECT "a"."ArticleId", "a"."AuthorPersonId", "a"."Body", "a"."CreatedAt", "a"."Description", "a"."Slug", "a"."Title", "a"."UpdatedAt"
    FROM "Articles" AS "a"
    WHERE "a"."Slug" = 'post-2'
    LIMIT 1
) AS "a0"
LEFT JOIN "Comments" AS "c" ON "a0"."ArticleId" = "c"."ArticleId"
ORDER BY "a0"."ArticleId"
-- q08 transaction rollback
INSERT INTO "Comments" ("ArticleId", "AuthorId", "Body", "CreatedAt", "UpdatedAt")
VALUES (@p0, @p1, @p2, @p3, @p4)
RETURNING "CommentId";

-- q08 transaction rollback
SELECT COUNT(*)
FROM "Comments" AS "c"
-- q08 transaction rollback
INSERT INTO "Persons" ("Bio", "Email", "Hash", "Image", "Salt", "Username")
VALUES (@p0, @p1, @p2, @p3, @p4, @p5)
RETURNING "PersonId";

-- q08 transaction rollback
SELECT EXISTS (
    SELECT 1
    FROM "Tags" AS "t"
    WHERE "t"."TagId" = 'half')
-- q09 unique violation
INSERT INTO "Persons" ("Bio", "Email", "Hash", "Image", "Salt", "Username")
VALUES (@p0, @p1, @p2, @p3, @p4, @p5)
RETURNING "PersonId";

-- q09 unique violation
INSERT INTO "Persons" ("Bio", "Email", "Hash", "Image", "Salt", "Username")
VALUES (@p0, @p1, @p2, @p3, @p4, @p5)
RETURNING "PersonId";

-- q09 unique violation
INSERT INTO "Articles" ("AuthorPersonId", "Body", "CreatedAt", "Description", "Slug", "Title", "UpdatedAt")
VALUES (@p0, @p1, @p2, @p3, @p4, @p5, @p6)
RETURNING "ArticleId";

-- q09 unique violation
INSERT INTO "ArticleFavorites" ("ArticleId", "PersonId")
VALUES (@p0, @p1);

-- q09 unique violation
INSERT INTO "ArticleFavorites" ("ArticleId", "PersonId")
VALUES (@p0, @p1);

-- q09 unique violation
INSERT INTO "Comments" ("ArticleId", "AuthorId", "Body", "CreatedAt", "UpdatedAt")
VALUES (@p0, @p1, @p2, @p3, @p4)
RETURNING "CommentId";

-- q10 null and case
SELECT "p"."Username"
FROM "Persons" AS "p"
WHERE "p"."Username" = 'Bob'
ORDER BY "p"."PersonId"
-- q10 null and case
SELECT "p"."Username"
FROM "Persons" AS "p"
WHERE "p"."Username" = @lower
ORDER BY "p"."PersonId"
-- q10 null and case
SELECT "p"."Username"
FROM "Persons" AS "p"
WHERE lower("p"."Username") = @lower
ORDER BY "p"."PersonId"
-- q10 null and case
SELECT "p"."Username"
FROM "Persons" AS "p"
WHERE "p"."Bio" IS NULL
ORDER BY "p"."PersonId"
-- q10 null and case
SELECT "p"."Username"
FROM "Persons" AS "p"
WHERE "p"."Bio" IS NULL
ORDER BY "p"."PersonId"
-- q10 null and case
SELECT "p"."Username"
FROM "Persons" AS "p"
WHERE "p"."Bio" <> 'x' OR "p"."Bio" IS NULL
ORDER BY "p"."PersonId"
-- q10 null and case
SELECT "p"."Username"
FROM "Persons" AS "p"
WHERE instr("p"."Username", 'AR') > 0
ORDER BY "p"."PersonId"
-- q10 null and case
SELECT "p"."Username"
FROM "Persons" AS "p"
WHERE instr("p"."Username", @wild) > 0
ORDER BY "p"."PersonId"
-- q10 null and case
SELECT "p"."Username"
FROM "Persons" AS "p"
WHERE "p"."Username" LIKE 'B%'
ORDER BY "p"."PersonId"
-- q10 null and case
SELECT "p"."Username"
FROM "Persons" AS "p"
WHERE instr("p"."Bio", 'दुनिया') > 0
ORDER BY "p"."PersonId"
-- q10 null and case
SELECT "p"."Username"
FROM "Persons" AS "p"
WHERE "p"."Username" IN (@names1, @names2, @names3)
ORDER BY "p"."PersonId"
-- q10 null and case
SELECT "p"."Username"
FROM "Persons" AS "p"
ORDER BY "p"."Bio", "p"."PersonId"
-- q10 null and case
SELECT "p"."Username"
FROM "Persons" AS "p"
ORDER BY "p"."Username"
-- q10 null and case
SELECT "t"."TagId"
FROM "Tags" AS "t"
ORDER BY "t"."TagId"
