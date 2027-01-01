-- SQL Server: statement text only, NOT RUN (no server). Answers were made up.
## AddOne
SET IMPLICIT_TRANSACTIONS OFF; SET NOCOUNT ON; INSERT INTO [Authors] ([Email], [Name], [Nick]) OUTPUT INSERTED.[Id] VALUES (@p0, @p1, @p2);  [@p0:String, @p1:String, @p2:String=null]
## AddGraph
BEGIN ReadCommitted
SET IMPLICIT_TRANSACTIONS OFF; SET NOCOUNT ON; INSERT INTO [Articles] ([AuthorId], [Slug], [Title]) OUTPUT INSERTED.[Id] VALUES (@p0, @p1, @p2);  [@p0:Int32, @p1:String, @p2:String]
SET NOCOUNT ON; INSERT INTO [ArticleTags] ([ArticleId], [TagId]) VALUES (@p3, @p4); MERGE [Comments] USING ( VALUES (@p5, @p6, @p7, 0), (@p8, @p9, @p10, 1)) AS i ([ArticleId], [AuthorId], [Body], _Position) ON 1=0 WHEN NOT MATCHED THEN INSERT ([ArticleId], [AuthorId], [Body]) VALUES (i.[ArticleId], i.[AuthorId], i.[Body]) OUTPUT INSERTED.[Id], i._Position;  [@p3:Int32, @p4:String, @p5:Int32, @p6:Int32=null, @p7:String, @p8:Int32, @p9:Int32, @p10:String]
COMMIT
## AddNewParent
BEGIN ReadCommitted
SET IMPLICIT_TRANSACTIONS OFF; SET NOCOUNT ON; INSERT INTO [Authors] ([Email], [Name], [Nick]) OUTPUT INSERTED.[Id] VALUES (@p0, @p1, @p2);  [@p0:String, @p1:String, @p2:String=null]
SET IMPLICIT_TRANSACTIONS OFF; SET NOCOUNT ON; INSERT INTO [Articles] ([AuthorId], [Slug], [Title]) OUTPUT INSERTED.[Id] VALUES (@p3, @p4, @p5);  [@p3:Int32, @p4:String, @p5:String]
SET IMPLICIT_TRANSACTIONS OFF; SET NOCOUNT ON; INSERT INTO [Comments] ([ArticleId], [AuthorId], [Body]) OUTPUT INSERTED.[Id] VALUES (@p6, @p7, @p8);  [@p6:Int32, @p7:Int32=null, @p8:String]
COMMIT
## AddMany
SET IMPLICIT_TRANSACTIONS OFF; SET NOCOUNT ON; MERGE [Samples] USING ( VALUES (@p0, @p1, @p2, @p3, @p4, @p5, @p6, 0), (@p7, @p8, @p9, @p10, @p11, @p12, @p13, 1), (@p14, @p15, @p16, @p17, @p18, @p19, @p20, 2)) AS i ([Amount], [At], [Code], [Count], [Loose], [Note], [Text], _Position) ON 1=0 WHEN NOT MATCHED THEN INSERT ([Amount], [At], [Code], [Count], [Loose], [Note], [Text]) VALUES (i.[Amount], i.[At], i.[Code], i.[Count], i.[Loose], i.[Note], i.[Text]) OUTPUT INSERTED.[Id], i._Position;  [@p0:Decimal, @p1:DateTime2, @p2:String=null, @p3:Int32, @p4:DateTime2=null, @p5:String=null, @p6:String, @p7:Decimal, @p8:DateTime2, @p9:String=null, @p10:Int32, @p11:DateTime2=null, @p12:String=null, @p13:String, @p14:Decimal, @p15:DateTime2, @p16:String=null, @p17:Int32, @p18:DateTime2=null, @p19:String=null, @p20:String]
## AddMixedKinds
BEGIN ReadCommitted
SET NOCOUNT ON; INSERT INTO [Folders] ([Name]) OUTPUT INSERTED.[Id] VALUES (@p0); INSERT INTO [Tags] ([TagId]) VALUES (@p1); INSERT INTO [ArticleTags] ([ArticleId], [TagId]) VALUES (@p2, @p3);  [@p0:String, @p1:String, @p2:Int32, @p3:String]
COMMIT
## JoinAddRemove
SELECT [a1].[Id], [a1].[AuthorId], [a1].[Slug], [a1].[Title], [a0].[ArticleId], [a0].[TagId] FROM ( SELECT TOP(1) [a].[Id], [a].[AuthorId], [a].[Slug], [a].[Title] FROM [Articles] AS [a] WHERE [a].[Id] = 1 ) AS [a1] LEFT JOIN [ArticleTags] AS [a0] ON [a1].[Id] = [a0].[ArticleId] ORDER BY [a1].[Id], [a0].[ArticleId]  []
-- stopped here (InvalidOperationException): the text above may be incomplete
## ChangeOne
SELECT TOP(1) [s].[Id], [s].[Amount], [s].[At], [s].[Code], [s].[Count], [s].[Loose], [s].[Note], [s].[Text] FROM [Samples] AS [s] WHERE [s].[Id] = 1  []
SET IMPLICIT_TRANSACTIONS OFF; SET NOCOUNT ON; UPDATE [Samples] SET [Text] = @p0 OUTPUT 1 WHERE [Id] = @p1;  [@p1:Int32, @p0:String]
## ChangeNothing
SELECT TOP(1) [s].[Id], [s].[Amount], [s].[At], [s].[Code], [s].[Count], [s].[Loose], [s].[Note], [s].[Text] FROM [Samples] AS [s] WHERE [s].[Id] = 1  []
## AssignSame
SELECT TOP(1) [s].[Id], [s].[Amount], [s].[At], [s].[Code], [s].[Count], [s].[Loose], [s].[Note], [s].[Text] FROM [Samples] AS [s] WHERE [s].[Id] = 1  []
SET IMPLICIT_TRANSACTIONS OFF; SET NOCOUNT ON; UPDATE [Samples] SET [Count] = @p0, [Text] = @p1 OUTPUT 1 WHERE [Id] = @p2;  [@p2:Int32, @p0:Int32, @p1:String]
## ChangeAndBack
SELECT TOP(1) [s].[Id], [s].[Amount], [s].[At], [s].[Code], [s].[Count], [s].[Loose], [s].[Note], [s].[Text] FROM [Samples] AS [s] WHERE [s].[Id] = 1  []
SET IMPLICIT_TRANSACTIONS OFF; SET NOCOUNT ON; UPDATE [Samples] SET [Text] = @p0 OUTPUT 1 WHERE [Id] = @p1;  [@p1:Int32, @p0:String]
## SetNull
SELECT TOP(1) [s].[Id], [s].[Amount], [s].[At], [s].[Code], [s].[Count], [s].[Loose], [s].[Note], [s].[Text] FROM [Samples] AS [s] WHERE [s].[Id] = 1  []
SET IMPLICIT_TRANSACTIONS OFF; SET NOCOUNT ON; UPDATE [Samples] SET [Note] = @p0 OUTPUT 1 WHERE [Id] = @p1;  [@p1:Int32, @p0:String=null]
## MoveByNavigation
SELECT TOP(1) [c].[Id], [c].[ArticleId], [c].[AuthorId], [c].[Body] FROM [Comments] AS [c] WHERE [c].[Id] = 1  []
SELECT TOP(1) [a].[Id], [a].[AuthorId], [a].[Slug], [a].[Title] FROM [Articles] AS [a] WHERE [a].[Id] = 2  []
SET IMPLICIT_TRANSACTIONS OFF; SET NOCOUNT ON; UPDATE [Comments] SET [ArticleId] = @p0 OUTPUT 1 WHERE [Id] = @p1;  [@p1:Int32, @p0:Int32]
## RemoveOne
SELECT TOP(1) [c].[Id], [c].[ArticleId], [c].[AuthorId], [c].[Body] FROM [Comments] AS [c] WHERE [c].[Id] = 1  []
SET IMPLICIT_TRANSACTIONS OFF; SET NOCOUNT ON; DELETE FROM [Comments] OUTPUT 1 WHERE [Id] = @p0;  [@p0:Int32]
## CascadeByDatabase
SELECT TOP(1) [a].[Id], [a].[AuthorId], [a].[Slug], [a].[Title] FROM [Articles] AS [a] WHERE [a].[Id] = 1  []
SET IMPLICIT_TRANSACTIONS OFF; SET NOCOUNT ON; DELETE FROM [Articles] OUTPUT 1 WHERE [Id] = @p0;  [@p0:Int32]
## CascadeLoaded
SELECT [a1].[Id], [a1].[AuthorId], [a1].[Slug], [a1].[Title], [c].[Id], [c].[ArticleId], [c].[AuthorId], [c].[Body], [a0].[ArticleId], [a0].[TagId] FROM ( SELECT TOP(1) [a].[Id], [a].[AuthorId], [a].[Slug], [a].[Title] FROM [Articles] AS [a] WHERE [a].[Id] = 1 ) AS [a1] LEFT JOIN [Comments] AS [c] ON [a1].[Id] = [c].[ArticleId] LEFT JOIN [ArticleTags] AS [a0] ON [a1].[Id] = [a0].[ArticleId] ORDER BY [a1].[Id], [c].[Id], [a0].[ArticleId]  []
BEGIN ReadCommitted
SET NOCOUNT ON; DELETE FROM [ArticleTags] OUTPUT 1 WHERE [ArticleId] = @p0 AND [TagId] = @p1; DELETE FROM [Comments] OUTPUT 1 WHERE [Id] = @p2; DELETE FROM [Articles] OUTPUT 1 WHERE [Id] = @p3;  [@p0:Int32, @p1:String, @p2:Int32, @p3:Int32]
COMMIT
## CascadeByClient
SELECT [f0].[Id], [f0].[Name], [e].[Id], [e].[FolderId], [e].[Name] FROM ( SELECT TOP(1) [f].[Id], [f].[Name] FROM [Folders] AS [f] WHERE [f].[Id] = 1 ) AS [f0] LEFT JOIN [Entries] AS [e] ON [f0].[Id] = [e].[FolderId] ORDER BY [f0].[Id]  []
BEGIN ReadCommitted
SET NOCOUNT ON; DELETE FROM [Entries] OUTPUT 1 WHERE [Id] = @p0; DELETE FROM [Folders] OUTPUT 1 WHERE [Id] = @p1;  [@p0:Int32, @p1:Int32]
COMMIT
## CascadeClientNotLoaded
SELECT TOP(1) [f].[Id], [f].[Name] FROM [Folders] AS [f] WHERE [f].[Id] = 1  []
SET IMPLICIT_TRANSACTIONS OFF; SET NOCOUNT ON; DELETE FROM [Folders] OUTPUT 1 WHERE [Id] = @p0;  [@p0:Int32]
## OptionalChildrenSetNull
SELECT [a0].[Id], [a0].[Email], [a0].[Name], [a0].[Nick], [c].[Id], [c].[ArticleId], [c].[AuthorId], [c].[Body] FROM ( SELECT TOP(1) [a].[Id], [a].[Email], [a].[Name], [a].[Nick] FROM [Authors] AS [a] WHERE [a].[Id] = 3 ) AS [a0] LEFT JOIN [Comments] AS [c] ON [a0].[Id] = [c].[AuthorId] ORDER BY [a0].[Id]  []
BEGIN ReadCommitted
SET NOCOUNT ON; UPDATE [Comments] SET [AuthorId] = @p0 OUTPUT 1 WHERE [Id] = @p1; DELETE FROM [Authors] OUTPUT 1 WHERE [Id] = @p2;  [@p1:Int32, @p0:Int32=null, @p2:Int32]
COMMIT
## RestrictedDelete
SELECT TOP(1) [a].[Id], [a].[Email], [a].[Name], [a].[Nick] FROM [Authors] AS [a] WHERE [a].[Id] = 1  []
SET IMPLICIT_TRANSACTIONS OFF; SET NOCOUNT ON; DELETE FROM [Authors] OUTPUT 1 WHERE [Id] = @p0;  [@p0:Int32]
## RestrictedDeleteLoaded
SELECT [a1].[Id], [a1].[Email], [a1].[Name], [a1].[Nick], [a0].[Id], [a0].[AuthorId], [a0].[Slug], [a0].[Title] FROM ( SELECT TOP(1) [a].[Id], [a].[Email], [a].[Name], [a].[Nick] FROM [Authors] AS [a] WHERE [a].[Id] = 1 ) AS [a1] LEFT JOIN [Articles] AS [a0] ON [a1].[Id] = [a0].[AuthorId] ORDER BY [a1].[Id]  []
-- stopped here (InvalidOperationException): the text above may be incomplete
## OrphanRemoved
SELECT [a0].[Id], [a0].[AuthorId], [a0].[Slug], [a0].[Title], [c].[Id], [c].[ArticleId], [c].[AuthorId], [c].[Body] FROM ( SELECT TOP(1) [a].[Id], [a].[AuthorId], [a].[Slug], [a].[Title] FROM [Articles] AS [a] WHERE [a].[Id] = 1 ) AS [a0] LEFT JOIN [Comments] AS [c] ON [a0].[Id] = [c].[ArticleId] ORDER BY [a0].[Id]  []
-- stopped here (InvalidOperationException): the text above may be incomplete
## ChildWithoutParent
SET IMPLICIT_TRANSACTIONS OFF; SET NOCOUNT ON; INSERT INTO [Comments] ([ArticleId], [AuthorId], [Body]) OUTPUT INSERTED.[Id] VALUES (@p0, @p1, @p2);  [@p0:Int32, @p1:Int32=null, @p2:String]
## ForeignKeyViolation
SET IMPLICIT_TRANSACTIONS OFF; SET NOCOUNT ON; INSERT INTO [Articles] ([AuthorId], [Slug], [Title]) OUTPUT INSERTED.[Id] VALUES (@p0, @p1, @p2);  [@p0:Int32, @p1:String, @p2:String]
## RemoveThenAddSameKey
SELECT TOP(1) [a].[ArticleId], [a].[TagId] FROM [ArticleTags] AS [a] WHERE [a].[ArticleId] = 1 AND [a].[TagId] = N'a'  []
BEGIN ReadCommitted
SET NOCOUNT ON; DELETE FROM [ArticleTags] OUTPUT 1 WHERE [ArticleId] = @p0 AND [TagId] = @p1; INSERT INTO [ArticleTags] ([ArticleId], [TagId]) VALUES (@p2, @p3);  [@p0:Int32, @p1:String, @p2:Int32, @p3:String]
COMMIT
## AddSameKeyTwice
-- stopped here (InvalidOperationException): the text above may be incomplete
## LoadedTwice
SELECT TOP(1) [s].[Id], [s].[Amount], [s].[At], [s].[Code], [s].[Count], [s].[Loose], [s].[Note], [s].[Text] FROM [Samples] AS [s] WHERE [s].[Id] = 1  []
SELECT TOP(1) [s].[Id], [s].[Amount], [s].[At], [s].[Code], [s].[Count], [s].[Loose], [s].[Note], [s].[Text] FROM [Samples] AS [s] WHERE [s].[Id] = 1  []
SET IMPLICIT_TRANSACTIONS OFF; SET NOCOUNT ON; UPDATE [Samples] SET [Text] = @p0 OUTPUT 1 WHERE [Id] = @p1;  [@p1:Int32, @p0:String]
## QueryAfterChange
SELECT TOP(1) [s].[Id], [s].[Amount], [s].[At], [s].[Code], [s].[Count], [s].[Loose], [s].[Note], [s].[Text] FROM [Samples] AS [s] WHERE [s].[Id] = 1  []
SELECT TOP(1) [s].[Id], [s].[Amount], [s].[At], [s].[Code], [s].[Count], [s].[Loose], [s].[Note], [s].[Text] FROM [Samples] AS [s] WHERE [s].[Text] = N'one'  []
SELECT COUNT(*) FROM [Samples] AS [s] WHERE [s].[Text] = N'unsaved'  []
## NoTrackingChange
SELECT TOP(1) [s].[Id], [s].[Amount], [s].[At], [s].[Code], [s].[Count], [s].[Loose], [s].[Note], [s].[Text] FROM [Samples] AS [s] WHERE [s].[Id] = 1  []
## UpdateDetached
SET IMPLICIT_TRANSACTIONS OFF; SET NOCOUNT ON; UPDATE [Samples] SET [Amount] = @p0, [At] = @p1, [Code] = @p2, [Count] = @p3, [Loose] = @p4, [Note] = @p5, [Text] = @p6 OUTPUT 1 WHERE [Id] = @p7;  [@p7:Int32, @p0:Decimal, @p1:DateTime2, @p2:String=null, @p3:Int32, @p4:DateTime2=null, @p5:String=null, @p6:String]
## UpdateMissing
SET IMPLICIT_TRANSACTIONS OFF; SET NOCOUNT ON; UPDATE [Samples] SET [Amount] = @p0, [At] = @p1, [Code] = @p2, [Count] = @p3, [Loose] = @p4, [Note] = @p5, [Text] = @p6 OUTPUT 1 WHERE [Id] = @p7;  [@p7:Int32, @p0:Decimal, @p1:DateTime2, @p2:String=null, @p3:Int32, @p4:DateTime2=null, @p5:String=null, @p6:String]
## UpdateWithoutKey
SET IMPLICIT_TRANSACTIONS OFF; SET NOCOUNT ON; INSERT INTO [Samples] ([Amount], [At], [Code], [Count], [Loose], [Note], [Text]) OUTPUT INSERTED.[Id] VALUES (@p0, @p1, @p2, @p3, @p4, @p5, @p6);  [@p0:Decimal, @p1:DateTime2, @p2:String=null, @p3:Int32, @p4:DateTime2=null, @p5:String=null, @p6:String]
## UpdateTracked
SELECT TOP(1) [s].[Id], [s].[Amount], [s].[At], [s].[Code], [s].[Count], [s].[Loose], [s].[Note], [s].[Text] FROM [Samples] AS [s] WHERE [s].[Id] = 1  []
SET IMPLICIT_TRANSACTIONS OFF; SET NOCOUNT ON; UPDATE [Samples] SET [Amount] = @p0, [At] = @p1, [Code] = @p2, [Count] = @p3, [Loose] = @p4, [Note] = @p5, [Text] = @p6 OUTPUT 1 WHERE [Id] = @p7;  [@p7:Int32, @p0:Decimal, @p1:DateTime2, @p2:String, @p3:Int32, @p4:DateTime2, @p5:String, @p6:String]
## AttachThenChange
SET IMPLICIT_TRANSACTIONS OFF; SET NOCOUNT ON; UPDATE [Samples] SET [Count] = @p0 OUTPUT 1 WHERE [Id] = @p1;  [@p1:Int32, @p0:Int32]
## TwoSaves
SET IMPLICIT_TRANSACTIONS OFF; SET NOCOUNT ON; INSERT INTO [Samples] ([Amount], [At], [Code], [Count], [Loose], [Note], [Text]) OUTPUT INSERTED.[Id] VALUES (@p0, @p1, @p2, @p3, @p4, @p5, @p6);  [@p0:Decimal, @p1:DateTime2, @p2:String=null, @p3:Int32, @p4:DateTime2=null, @p5:String=null, @p6:String]
SET IMPLICIT_TRANSACTIONS OFF; SET NOCOUNT ON; UPDATE [Samples] SET [Count] = @p0 OUTPUT 1 WHERE [Id] = @p1;  [@p1:Int32, @p0:Int32]
## FailHalfway
BEGIN ReadCommitted
SET NOCOUNT ON; MERGE [Authors] USING ( VALUES (@p0, @p1, @p2, 0), (@p3, @p4, @p5, 1)) AS i ([Email], [Name], [Nick], _Position) ON 1=0 WHEN NOT MATCHED THEN INSERT ([Email], [Name], [Nick]) VALUES (i.[Email], i.[Name], i.[Nick]) OUTPUT INSERTED.[Id], i._Position; INSERT INTO [Tags] ([TagId]) VALUES (@p6);  [@p0:String, @p1:String, @p2:String=null, @p3:String, @p4:String, @p5:String=null, @p6:String]
COMMIT
## SaveAgainAfterFailure
SET IMPLICIT_TRANSACTIONS OFF; SET NOCOUNT ON; MERGE [Authors] USING ( VALUES (@p0, @p1, @p2, 0), (@p3, @p4, @p5, 1)) AS i ([Email], [Name], [Nick], _Position) ON 1=0 WHEN NOT MATCHED THEN INSERT ([Email], [Name], [Nick]) VALUES (i.[Email], i.[Name], i.[Nick]) OUTPUT INSERTED.[Id], i._Position;  [@p0:String, @p1:String, @p2:String=null, @p3:String, @p4:String, @p5:String=null]
## OtherChangesOtherColumn
SELECT TOP(1) [s].[Id], [s].[Amount], [s].[At], [s].[Code], [s].[Count], [s].[Loose], [s].[Note], [s].[Text] FROM [Samples] AS [s] WHERE [s].[Id] = 1  []
SET IMPLICIT_TRANSACTIONS OFF; SET NOCOUNT ON; UPDATE [Samples] SET [Text] = @p0 OUTPUT 1 WHERE [Id] = @p1;  [@p1:Int32, @p0:String]
## OtherChangesSameColumn
SELECT TOP(1) [s].[Id], [s].[Amount], [s].[At], [s].[Code], [s].[Count], [s].[Loose], [s].[Note], [s].[Text] FROM [Samples] AS [s] WHERE [s].[Id] = 1  []
SET IMPLICIT_TRANSACTIONS OFF; SET NOCOUNT ON; UPDATE [Samples] SET [Text] = @p0 OUTPUT 1 WHERE [Id] = @p1;  [@p1:Int32, @p0:String]
## OtherDeletesThenUpdate
SELECT TOP(1) [s].[Id], [s].[Amount], [s].[At], [s].[Code], [s].[Count], [s].[Loose], [s].[Note], [s].[Text] FROM [Samples] AS [s] WHERE [s].[Id] = 1  []
SET IMPLICIT_TRANSACTIONS OFF; SET NOCOUNT ON; UPDATE [Samples] SET [Text] = @p0 OUTPUT 1 WHERE [Id] = @p1;  [@p1:Int32, @p0:String]
## OtherDeletesThenDelete
SELECT TOP(1) [s].[Id], [s].[Amount], [s].[At], [s].[Code], [s].[Count], [s].[Loose], [s].[Note], [s].[Text] FROM [Samples] AS [s] WHERE [s].[Id] = 1  []
SET IMPLICIT_TRANSACTIONS OFF; SET NOCOUNT ON; DELETE FROM [Samples] OUTPUT 1 WHERE [Id] = @p0;  [@p0:Int32]
## TokenUpdate
SELECT TOP(1) [t].[Id], [t].[Priority], [t].[Title], [t].[Version] FROM [Tickets] AS [t] WHERE [t].[Id] = 1  []
SET IMPLICIT_TRANSACTIONS OFF; SET NOCOUNT ON; UPDATE [Tickets] SET [Priority] = @p0, [Version] = @p1 OUTPUT 1 WHERE [Id] = @p2 AND [Version] = @p3;  [@p2:Int32, @p0:Int32, @p1:Int32, @p3:Int32]
## TokenConflict
SELECT TOP(1) [t].[Id], [t].[Priority], [t].[Title], [t].[Version] FROM [Tickets] AS [t] WHERE [t].[Id] = 1  []
SET IMPLICIT_TRANSACTIONS OFF; SET NOCOUNT ON; UPDATE [Tickets] SET [Priority] = @p0 OUTPUT 1 WHERE [Id] = @p1 AND [Version] = @p2;  [@p1:Int32, @p0:Int32, @p2:Int32]
## TransactionCommit
BEGIN ReadCommitted
SAVEPOINT
SET IMPLICIT_TRANSACTIONS OFF; SET NOCOUNT ON; INSERT INTO [Folders] ([Name]) OUTPUT INSERTED.[Id] VALUES (@p0);  [@p0:String]
SET IMPLICIT_TRANSACTIONS OFF; SET NOCOUNT ON; INSERT INTO [Entries] ([FolderId], [Name]) OUTPUT INSERTED.[Id] VALUES (@p0, @p1);  [@p0:Int32, @p1:String]
COMMIT
## TransactionRollback
BEGIN ReadCommitted
SAVEPOINT
SET IMPLICIT_TRANSACTIONS OFF; SET NOCOUNT ON; INSERT INTO [Folders] ([Name]) OUTPUT INSERTED.[Id] VALUES (@p0);  [@p0:String]
ROLLBACK
## ThrowAfterSave
BEGIN ReadCommitted
SAVEPOINT
SET IMPLICIT_TRANSACTIONS OFF; SET NOCOUNT ON; INSERT INTO [Folders] ([Name]) OUTPUT INSERTED.[Id] VALUES (@p0);  [@p0:String]
-- stopped here (InvalidOperationException): the text above may be incomplete
## ReadAfterSaveInTransaction
BEGIN ReadCommitted
SELECT COUNT(*) FROM [Folders] AS [f]  []
SET IMPLICIT_TRANSACTIONS OFF; SET NOCOUNT ON; INSERT INTO [Folders] ([Name]) OUTPUT INSERTED.[Id] VALUES (@p0);  [@p0:String]
SELECT COUNT(*) FROM [Folders] AS [f]  []
ROLLBACK
SELECT COUNT(*) FROM [Folders] AS [f]  []
## FailInsideTransaction
BEGIN ReadCommitted
SAVEPOINT
SET IMPLICIT_TRANSACTIONS OFF; SET NOCOUNT ON; INSERT INTO [Folders] ([Name]) OUTPUT INSERTED.[Id] VALUES (@p0);  [@p0:String]
SET IMPLICIT_TRANSACTIONS OFF; SET NOCOUNT ON; INSERT INTO [Authors] ([Email], [Name], [Nick]) OUTPUT INSERTED.[Id] VALUES (@p0, @p1, @p2);  [@p0:String, @p1:String, @p2:String=null]
COMMIT
SELECT COUNT(*) FROM [Folders] AS [f]  []
## BulkUpdate
SELECT TOP(1) [s].[Id], [s].[Amount], [s].[At], [s].[Code], [s].[Count], [s].[Loose], [s].[Note], [s].[Text] FROM [Samples] AS [s] WHERE [s].[Id] = 1  []
UPDATE [s] SET [s].[Text] = @p, [s].[Count] = [s].[Count] + 1 FROM [Samples] AS [s] WHERE [s].[Id] <= 2  [@p:String]
SELECT TOP(1) [s].[Id], [s].[Amount], [s].[At], [s].[Code], [s].[Count], [s].[Loose], [s].[Note], [s].[Text] FROM [Samples] AS [s] WHERE [s].[Id] = 1  []
## BulkDelete
DELETE FROM [a] FROM [Articles] AS [a] WHERE [a].[Id] = 1  []
## DefaultsFromDatabase
SET IMPLICIT_TRANSACTIONS OFF; SET NOCOUNT ON; INSERT INTO [Gadgets] ([Name]) OUTPUT INSERTED.[Id], INSERTED.[Made], INSERTED.[Qty], INSERTED.[Status], INSERTED.[Total] VALUES (@p0);  [@p0:String]
## DefaultOverridden
SET IMPLICIT_TRANSACTIONS OFF; SET NOCOUNT ON; INSERT INTO [Gadgets] ([Name], [Status]) OUTPUT INSERTED.[Id], INSERTED.[Made], INSERTED.[Qty], INSERTED.[Total] VALUES (@p0, @p1);  [@p0:String, @p1:String]
## ComputedAfterUpdate
SELECT TOP(1) [g].[Id], [g].[Made], [g].[Name], [g].[Qty], [g].[Status], [g].[Total] FROM [Gadgets] AS [g] WHERE [g].[Id] = 1  []
SET IMPLICIT_TRANSACTIONS OFF; SET NOCOUNT ON; UPDATE [Gadgets] SET [Qty] = @p0 OUTPUT INSERTED.[Total] WHERE [Id] = @p1;  [@p1:Int32, @p0:Int32]
## TooLong
SELECT TOP(1) [s].[Id], [s].[Amount], [s].[At], [s].[Code], [s].[Count], [s].[Loose], [s].[Note], [s].[Text] FROM [Samples] AS [s] WHERE [s].[Id] = 1  []
SET IMPLICIT_TRANSACTIONS OFF; SET NOCOUNT ON; UPDATE [Samples] SET [Code] = @p0 OUTPUT 1 WHERE [Id] = @p1;  [@p1:Int32, @p0:String]
## DecimalRounding
SET IMPLICIT_TRANSACTIONS OFF; SET NOCOUNT ON; INSERT INTO [Samples] ([Amount], [At], [Code], [Count], [Loose], [Note], [Text]) OUTPUT INSERTED.[Id] VALUES (@p0, @p1, @p2, @p3, @p4, @p5, @p6);  [@p0:Decimal, @p1:DateTime2, @p2:String=null, @p3:Int32, @p4:DateTime2=null, @p5:String=null, @p6:String]
## DecimalScale
SELECT TOP(1) [s].[Id], [s].[Amount], [s].[At], [s].[Code], [s].[Count], [s].[Loose], [s].[Note], [s].[Text] FROM [Samples] AS [s] WHERE [s].[Id] = 1  []
SET IMPLICIT_TRANSACTIONS OFF; SET NOCOUNT ON; UPDATE [Samples] SET [Amount] = @p0 OUTPUT 1 WHERE [Id] = @p1;  [@p1:Int32, @p0:Decimal]
## DateUtc
SET IMPLICIT_TRANSACTIONS OFF; SET NOCOUNT ON; INSERT INTO [Samples] ([Amount], [At], [Code], [Count], [Loose], [Note], [Text]) OUTPUT INSERTED.[Id] VALUES (@p0, @p1, @p2, @p3, @p4, @p5, @p6);  [@p0:Decimal, @p1:DateTime2, @p2:String=null, @p3:Int32, @p4:DateTime2=null, @p5:String=null, @p6:String]
## DateUnspecified
SET IMPLICIT_TRANSACTIONS OFF; SET NOCOUNT ON; INSERT INTO [Samples] ([Amount], [At], [Code], [Count], [Loose], [Note], [Text]) OUTPUT INSERTED.[Id] VALUES (@p0, @p1, @p2, @p3, @p4, @p5, @p6);  [@p0:Decimal, @p1:DateTime2, @p2:String=null, @p3:Int32, @p4:DateTime2=null, @p5:String=null, @p6:String]
## NullAndEmpty
SET IMPLICIT_TRANSACTIONS OFF; SET NOCOUNT ON; MERGE [Samples] USING ( VALUES (@p0, @p1, @p2, @p3, @p4, @p5, @p6, 0), (@p7, @p8, @p9, @p10, @p11, @p12, @p13, 1)) AS i ([Amount], [At], [Code], [Count], [Loose], [Note], [Text], _Position) ON 1=0 WHEN NOT MATCHED THEN INSERT ([Amount], [At], [Code], [Count], [Loose], [Note], [Text]) VALUES (i.[Amount], i.[At], i.[Code], i.[Count], i.[Loose], i.[Note], i.[Text]) OUTPUT INSERTED.[Id], i._Position;  [@p0:Decimal, @p1:DateTime2, @p2:String=null, @p3:Int32, @p4:DateTime2=null, @p5:String, @p6:String, @p7:Decimal, @p8:DateTime2, @p9:String=null, @p10:Int32, @p11:DateTime2=null, @p12:String=null, @p13:String]
SELECT COUNT(*) FROM [Samples] AS [s] WHERE [s].[Note] IS NULL  []
SELECT COUNT(*) FROM [Samples] AS [s] WHERE [s].[Note] = N''  []
## NonLatin
SET IMPLICIT_TRANSACTIONS OFF; SET NOCOUNT ON; INSERT INTO [Samples] ([Amount], [At], [Code], [Count], [Loose], [Note], [Text]) OUTPUT INSERTED.[Id] VALUES (@p0, @p1, @p2, @p3, @p4, @p5, @p6);  [@p0:Decimal, @p1:DateTime2, @p2:String=null, @p3:Int32, @p4:DateTime2=null, @p5:String=null, @p6:String]
## OverrideSaves
SET IMPLICIT_TRANSACTIONS OFF; SET NOCOUNT ON; INSERT INTO [Persons] ([Email], [Phone], [Username]) OUTPUT INSERTED.[Id] VALUES (@p0, @p1, @p2);  [@p0:String, @p1:String, @p2:String]
## UniqueMapped
SET IMPLICIT_TRANSACTIONS OFF; SET NOCOUNT ON; INSERT INTO [Persons] ([Email], [Phone], [Username]) OUTPUT INSERTED.[Id] VALUES (@p0, @p1, @p2);  [@p0:String, @p1:String, @p2:String]
## UniqueMappedOnUpdate
SET IMPLICIT_TRANSACTIONS OFF; SET NOCOUNT ON; INSERT INTO [Persons] ([Email], [Phone], [Username]) OUTPUT INSERTED.[Id] VALUES (@p0, @p1, @p2);  [@p0:String, @p1:String, @p2:String]
SELECT TOP(1) [p].[Id], [p].[Email], [p].[Phone], [p].[Username] FROM [Persons] AS [p] WHERE [p].[Username] = N'bob'  []
SET IMPLICIT_TRANSACTIONS OFF; SET NOCOUNT ON; UPDATE [Persons] SET [Username] = @p0 OUTPUT 1 WHERE [Id] = @p1;  [@p1:Int32, @p0:String]
## UniqueNotMapped
SET IMPLICIT_TRANSACTIONS OFF; SET NOCOUNT ON; INSERT INTO [Persons] ([Email], [Phone], [Username]) OUTPUT INSERTED.[Id] VALUES (@p0, @p1, @p2);  [@p0:String, @p1:String, @p2:String]
## AuditAdd
SET IMPLICIT_TRANSACTIONS OFF; SET NOCOUNT ON; INSERT INTO [TodoItems] ([Created], [CreatedBy], [Done], [LastModified], [LastModifiedBy], [Title]) OUTPUT INSERTED.[Id] VALUES (@p0, @p1, @p2, @p3, @p4, @p5);  [@p0:DateTime2, @p1:String, @p2:Boolean, @p3:DateTime2, @p4:String, @p5:String]
## AuditUpdate
SELECT TOP(1) [t].[Id], [t].[Created], [t].[CreatedBy], [t].[Done], [t].[LastModified], [t].[LastModifiedBy], [t].[Title] FROM [TodoItems] AS [t] WHERE [t].[Id] = 1  []
SET IMPLICIT_TRANSACTIONS OFF; SET NOCOUNT ON; UPDATE [TodoItems] SET [Done] = @p0, [LastModified] = @p1, [LastModifiedBy] = @p2 OUTPUT 1 WHERE [Id] = @p3;  [@p3:Int32, @p0:Boolean, @p1:DateTime2, @p2:String]
## AuditNoChange
SELECT TOP(1) [t].[Id], [t].[Created], [t].[CreatedBy], [t].[Done], [t].[LastModified], [t].[LastModifiedBy], [t].[Title] FROM [TodoItems] AS [t] WHERE [t].[Id] = 1  []
## EventBeforeSave
BEGIN ReadCommitted
SET NOCOUNT ON; INSERT INTO [EventLogs] ([Name]) OUTPUT INSERTED.[Id] VALUES (@p0); INSERT INTO [TodoItems] ([Created], [CreatedBy], [Done], [LastModified], [LastModifiedBy], [Title]) OUTPUT INSERTED.[Id] VALUES (@p1, @p2, @p3, @p4, @p5, @p6);  [@p0:String, @p1:DateTime2, @p2:String, @p3:Boolean, @p4:DateTime2, @p5:String, @p6:String]
COMMIT
## EventBeforeSaveFails
-- stopped here (InvalidOperationException): the text above may be incomplete
## EventAfterSave
SET IMPLICIT_TRANSACTIONS OFF; SET NOCOUNT ON; INSERT INTO [Orders] ([Buyer]) OUTPUT INSERTED.[Id] VALUES (@p0);  [@p0:String]
SET IMPLICIT_TRANSACTIONS OFF; SET NOCOUNT ON; INSERT INTO [Outbox] ([Text]) OUTPUT INSERTED.[Id] VALUES (@p0);  [@p0:String]
## EventAfterSaveFails
SET IMPLICIT_TRANSACTIONS OFF; SET NOCOUNT ON; INSERT INTO [Orders] ([Buyer]) OUTPUT INSERTED.[Id] VALUES (@p0);  [@p0:String]
-- stopped here (InvalidOperationException): the text above may be incomplete
## HiLoIds
SELECT NEXT VALUE FOR [catalog_hilo]  []
-- stopped here (InvalidOperationException): the text above may be incomplete
