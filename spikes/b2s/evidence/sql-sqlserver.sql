-- q01 lookup by key
SELECT TOP(1) [a].[ArticleId], [a].[AuthorPersonId], [a].[Body], [a].[CreatedAt], [a].[Description], [a].[Slug], [a].[Title], [a].[UpdatedAt]
FROM [Articles] AS [a]
WHERE [a].[Slug] = N'post-2'
-- q02 count
-- @tag NVarChar size=450 precision=0 scale=0
-- @author NVarChar size=256 precision=0 scale=0
-- @favorited NVarChar size=256 precision=0 scale=0
SELECT COUNT(*)
FROM [Articles] AS [a]
LEFT JOIN [Persons] AS [p] ON [a].[AuthorPersonId] = [p].[PersonId]
WHERE EXISTS (
    SELECT 1
    FROM [ArticleTags] AS [a0]
    WHERE [a].[ArticleId] = [a0].[ArticleId] AND [a0].[TagId] = @tag) AND [p].[PersonId] IS NOT NULL AND [p].[Username] = @author AND EXISTS (
    SELECT 1
    FROM [ArticleFavorites] AS [a1]
    INNER JOIN [Persons] AS [p0] ON [a1].[PersonId] = [p0].[PersonId]
    WHERE [a].[ArticleId] = [a1].[ArticleId] AND [p0].[Username] = @favorited)
-- q02 page
-- @me Int size=0 precision=0 scale=0
-- @tag NVarChar size=450 precision=0 scale=0
-- @author NVarChar size=256 precision=0 scale=0
-- @favorited NVarChar size=256 precision=0 scale=0
-- @p Int size=0 precision=0 scale=0
-- @p4 Int size=0 precision=0 scale=0
SELECT [s].[Slug], [s].[Title], [s].[Description], [s].[CreatedAt], [s].[ArticleId], [s].[PersonId], [a2].[TagId], [a2].[ArticleId], [s].[c], [s].[c0], [s].[Username], [s].[c1]
FROM (
    SELECT [a].[Slug], [a].[Title], [a].[Description], [a].[CreatedAt], (
        SELECT COUNT(*)
        FROM [ArticleFavorites] AS [a3]
        WHERE [a].[ArticleId] = [a3].[ArticleId]) AS [c], CASE
        WHEN EXISTS (
            SELECT 1
            FROM [ArticleFavorites] AS [a4]
            WHERE [a].[ArticleId] = [a4].[ArticleId] AND [a4].[PersonId] = @me) THEN CAST(1 AS bit)
        ELSE CAST(0 AS bit)
    END AS [c0], [p].[Username], CASE
        WHEN [p].[PersonId] IS NOT NULL AND EXISTS (
            SELECT 1
            FROM [FollowedPeople] AS [f]
            WHERE [f].[ObserverId] = @me AND [f].[TargetId] = [p].[PersonId]) THEN CAST(1 AS bit)
        ELSE CAST(0 AS bit)
    END AS [c1], [a].[ArticleId], [p].[PersonId]
    FROM [Articles] AS [a]
    LEFT JOIN [Persons] AS [p] ON [a].[AuthorPersonId] = [p].[PersonId]
    WHERE EXISTS (
        SELECT 1
        FROM [ArticleTags] AS [a0]
        WHERE [a].[ArticleId] = [a0].[ArticleId] AND [a0].[TagId] = @tag) AND [p].[PersonId] IS NOT NULL AND [p].[Username] = @author AND EXISTS (
        SELECT 1
        FROM [ArticleFavorites] AS [a1]
        INNER JOIN [Persons] AS [p0] ON [a1].[PersonId] = [p0].[PersonId]
        WHERE [a].[ArticleId] = [a1].[ArticleId] AND [p0].[Username] = @favorited)
    ORDER BY [a].[CreatedAt] DESC, [a].[ArticleId] DESC
    OFFSET @p ROWS FETCH NEXT @p4 ROWS ONLY
) AS [s]
LEFT JOIN [ArticleTags] AS [a2] ON [s].[ArticleId] = [a2].[ArticleId]
ORDER BY [s].[CreatedAt] DESC, [s].[ArticleId] DESC, [s].[PersonId], [a2].[ArticleId]
-- q02 decimal filter
-- @min Decimal size=0 precision=18 scale=2
SELECT [s].[SampleId], [s].[Active], [s].[Amount], [s].[Code], [s].[Extra], [s].[Kind], [s].[Legacy], [s].[LongText], [s].[Note], [s].[Precise], [s].[Ref], [s].[Title], [s].[Zoned]
FROM [Samples] AS [s]
WHERE [s].[Amount] > @min
ORDER BY [s].[Amount] DESC
-- q03 include
SELECT [a0].[ArticleId], [a0].[AuthorPersonId], [a0].[Body], [a0].[CreatedAt], [a0].[Description], [a0].[Slug], [a0].[Title], [a0].[UpdatedAt], [s].[CommentId], [s].[ArticleId], [s].[AuthorId], [s].[Body], [s].[CreatedAt], [s].[UpdatedAt], [s].[PersonId], [s].[Bio], [s].[Email], [s].[Hash], [s].[Image], [s].[Salt], [s].[Username]
FROM (
    SELECT TOP(1) [a].[ArticleId], [a].[AuthorPersonId], [a].[Body], [a].[CreatedAt], [a].[Description], [a].[Slug], [a].[Title], [a].[UpdatedAt]
    FROM [Articles] AS [a]
    WHERE [a].[Slug] = N'post-1'
) AS [a0]
LEFT JOIN (
    SELECT [c].[CommentId], [c].[ArticleId], [c].[AuthorId], [c].[Body], [c].[CreatedAt], [c].[UpdatedAt], [p].[PersonId], [p].[Bio], [p].[Email], [p].[Hash], [p].[Image], [p].[Salt], [p].[Username]
    FROM [Comments] AS [c]
    INNER JOIN [Persons] AS [p] ON [c].[AuthorId] = [p].[PersonId]
) AS [s] ON [a0].[ArticleId] = [s].[ArticleId]
ORDER BY [a0].[ArticleId], [s].[CommentId]
-- q03 all data
SELECT [s].[ArticleId], [s].[AuthorPersonId], [s].[Body], [s].[CreatedAt], [s].[Description], [s].[Slug], [s].[Title], [s].[UpdatedAt], [s].[PersonId], [s].[Bio], [s].[Email], [s].[Hash], [s].[Image], [s].[Salt], [s].[Username], [a0].[ArticleId], [a0].[PersonId], [a1].[ArticleId], [a1].[TagId]
FROM (
    SELECT TOP(1) [a].[ArticleId], [a].[AuthorPersonId], [a].[Body], [a].[CreatedAt], [a].[Description], [a].[Slug], [a].[Title], [a].[UpdatedAt], [p].[PersonId], [p].[Bio], [p].[Email], [p].[Hash], [p].[Image], [p].[Salt], [p].[Username]
    FROM [Articles] AS [a]
    LEFT JOIN [Persons] AS [p] ON [a].[AuthorPersonId] = [p].[PersonId]
    WHERE [a].[Slug] = N'post-1'
) AS [s]
LEFT JOIN [ArticleFavorites] AS [a0] ON [s].[ArticleId] = [a0].[ArticleId]
LEFT JOIN [ArticleTags] AS [a1] ON [s].[ArticleId] = [a1].[ArticleId]
ORDER BY [s].[ArticleId], [s].[PersonId], [a0].[ArticleId], [a0].[PersonId], [a1].[ArticleId]
-- q04 feed count
-- @me Int size=0 precision=0 scale=0
SELECT COUNT(*)
FROM [Articles] AS [a]
LEFT JOIN [Persons] AS [p] ON [a].[AuthorPersonId] = [p].[PersonId]
WHERE [p].[PersonId] IS NOT NULL AND EXISTS (
    SELECT 1
    FROM [FollowedPeople] AS [f]
    WHERE [f].[ObserverId] = @me AND [f].[TargetId] = [p].[PersonId])
-- q04 exists
SELECT CASE
    WHEN EXISTS (
        SELECT 1
        FROM [Articles] AS [a]
        WHERE [a].[Slug] = N'post-1') THEN CAST(1 AS bit)
    ELSE CAST(0 AS bit)
END
-- q05 insert
-- @p0 Bit size=0 precision=0 scale=0
-- @p1 Decimal size=0 precision=18 scale=2
-- @p2 NVarChar size=64 precision=0 scale=0
-- @p3 Decimal size=0 precision=18 scale=2
-- @p4 Int size=0 precision=0 scale=0
-- @p5 DateTime size=0 precision=0 scale=0
-- @p6 NVarChar size=4000 precision=0 scale=0
-- @p7 NVarChar size=4000 precision=0 scale=0
-- @p8 DateTime2 size=0 precision=0 scale=0
-- @p9 UniqueIdentifier size=0 precision=0 scale=0
-- @p10 NVarChar size=4000 precision=0 scale=0
-- @p11 DateTimeOffset size=0 precision=0 scale=0
SET IMPLICIT_TRANSACTIONS OFF;
SET NOCOUNT ON;
INSERT INTO [Samples] ([Active], [Amount], [Code], [Extra], [Kind], [Legacy], [LongText], [Note], [Precise], [Ref], [Title], [Zoned])
OUTPUT INSERTED.[SampleId]
VALUES (@p0, @p1, @p2, @p3, @p4, @p5, @p6, @p7, @p8, @p9, @p10, @p11);

-- q05 insert with children
BEGIN TRANSACTION (isolation Unspecified)
-- q05 insert with children
-- @p0 Int size=0 precision=0 scale=0
-- @p1 NVarChar size=4000 precision=0 scale=0
-- @p2 DateTime2 size=0 precision=0 scale=0
-- @p3 NVarChar size=4000 precision=0 scale=0
-- @p4 NVarChar size=450 precision=0 scale=0
-- @p5 NVarChar size=4000 precision=0 scale=0
-- @p6 DateTime2 size=0 precision=0 scale=0
-- @p7 NVarChar size=450 precision=0 scale=0
SET NOCOUNT ON;
INSERT INTO [Articles] ([AuthorPersonId], [Body], [CreatedAt], [Description], [Slug], [Title], [UpdatedAt])
OUTPUT INSERTED.[ArticleId]
VALUES (@p0, @p1, @p2, @p3, @p4, @p5, @p6);
INSERT INTO [Tags] ([TagId])
VALUES (@p7);

-- q05 insert with children
-- @p8 Int size=0 precision=0 scale=0
-- @p9 NVarChar size=450 precision=0 scale=0
SET IMPLICIT_TRANSACTIONS OFF;
SET NOCOUNT ON;
INSERT INTO [ArticleTags] ([ArticleId], [TagId])
VALUES (@p8, @p9);

-- q06 update changed columns
-- @p1 Int size=0 precision=0 scale=0
-- @p0 NVarChar size=4000 precision=0 scale=0
SET IMPLICIT_TRANSACTIONS OFF;
SET NOCOUNT ON;
UPDATE [Persons] SET [Bio] = @p0
OUTPUT 1
WHERE [PersonId] = @p1;

-- q07 delete
-- @p0 Int size=0 precision=0 scale=0
SET IMPLICIT_TRANSACTIONS OFF;
SET NOCOUNT ON;
DELETE FROM [Articles]
OUTPUT 1
WHERE [ArticleId] = @p0;

-- q08 transaction
BEGIN TRANSACTION (isolation ReadCommitted)
-- q10 eq
SELECT [p].[PersonId], [p].[Bio], [p].[Email], [p].[Hash], [p].[Image], [p].[Salt], [p].[Username]
FROM [Persons] AS [p]
WHERE [p].[Username] = N'Bob'
-- q10 tolower
SELECT [p].[PersonId], [p].[Bio], [p].[Email], [p].[Hash], [p].[Image], [p].[Salt], [p].[Username]
FROM [Persons] AS [p]
WHERE LOWER([p].[Username]) = N'bob'
-- q10 null variable
SELECT [p].[PersonId], [p].[Bio], [p].[Email], [p].[Hash], [p].[Image], [p].[Salt], [p].[Username]
FROM [Persons] AS [p]
WHERE [p].[Bio] IS NULL
-- q10 not equal
SELECT [p].[PersonId], [p].[Bio], [p].[Email], [p].[Hash], [p].[Image], [p].[Salt], [p].[Username]
FROM [Persons] AS [p]
WHERE [p].[Bio] <> N'x' OR [p].[Bio] IS NULL
-- q10 contains
-- @wild_contains NVarChar size=256 precision=0 scale=0
SELECT [p].[PersonId], [p].[Bio], [p].[Email], [p].[Hash], [p].[Image], [p].[Salt], [p].[Username]
FROM [Persons] AS [p]
WHERE [p].[Username] LIKE @wild_contains ESCAPE N'\'
-- q10 starts with
SELECT [p].[PersonId], [p].[Bio], [p].[Email], [p].[Hash], [p].[Image], [p].[Salt], [p].[Username]
FROM [Persons] AS [p]
WHERE [p].[Username] LIKE N'B%'
-- q10 in list
-- @names1 NVarChar size=256 precision=0 scale=0
-- @names2 NVarChar size=256 precision=0 scale=0
-- @names3 NVarChar size=256 precision=0 scale=0
SELECT [p].[PersonId], [p].[Bio], [p].[Email], [p].[Hash], [p].[Image], [p].[Salt], [p].[Username]
FROM [Persons] AS [p]
WHERE [p].[Username] IN (@names1, @names2, @names3)
-- q10 order
SELECT [p].[PersonId], [p].[Bio], [p].[Email], [p].[Hash], [p].[Image], [p].[Salt], [p].[Username]
FROM [Persons] AS [p]
ORDER BY [p].[Bio]
