## AddOne
INSERT INTO "Authors" ("Email", "Name", "Nick") VALUES (@p0, @p1, @p2) RETURNING "Id";  [@p0:String, @p1:String, @p2:String=null]
## AddGraph
BEGIN Serializable
INSERT INTO "Articles" ("AuthorId", "Slug", "Title") VALUES (@p0, @p1, @p2) RETURNING "Id";  [@p0:Int32, @p1:String, @p2:String]
INSERT INTO "ArticleTags" ("ArticleId", "TagId") VALUES (@p3, @p4);  [@p3:Int32, @p4:String]
INSERT INTO "Comments" ("ArticleId", "AuthorId", "Body") VALUES (@p0, @p1, @p2) RETURNING "Id";  [@p0:Int32, @p1:Int32=null, @p2:String]
INSERT INTO "Comments" ("ArticleId", "AuthorId", "Body") VALUES (@p0, @p1, @p2) RETURNING "Id";  [@p0:Int32, @p1:Int32, @p2:String]
COMMIT
## AddNewParent
BEGIN Serializable
INSERT INTO "Authors" ("Email", "Name", "Nick") VALUES (@p0, @p1, @p2) RETURNING "Id";  [@p0:String, @p1:String, @p2:String=null]
INSERT INTO "Articles" ("AuthorId", "Slug", "Title") VALUES (@p3, @p4, @p5) RETURNING "Id";  [@p3:Int32, @p4:String, @p5:String]
INSERT INTO "Comments" ("ArticleId", "AuthorId", "Body") VALUES (@p6, @p7, @p8) RETURNING "Id";  [@p6:Int32, @p7:Int32=null, @p8:String]
COMMIT
## AddMany
BEGIN Serializable
INSERT INTO "Samples" ("Amount", "At", "Code", "Count", "Loose", "Note", "Text") VALUES (@p0, @p1, @p2, @p3, @p4, @p5, @p6) RETURNING "Id";  [@p0:Decimal, @p1:DateTime, @p2:String=null, @p3:Int32, @p4:DateTime=null, @p5:String=null, @p6:String]
INSERT INTO "Samples" ("Amount", "At", "Code", "Count", "Loose", "Note", "Text") VALUES (@p0, @p1, @p2, @p3, @p4, @p5, @p6) RETURNING "Id";  [@p0:Decimal, @p1:DateTime, @p2:String=null, @p3:Int32, @p4:DateTime=null, @p5:String=null, @p6:String]
INSERT INTO "Samples" ("Amount", "At", "Code", "Count", "Loose", "Note", "Text") VALUES (@p0, @p1, @p2, @p3, @p4, @p5, @p6) RETURNING "Id";  [@p0:Decimal, @p1:DateTime, @p2:String=null, @p3:Int32, @p4:DateTime=null, @p5:String=null, @p6:String]
COMMIT
## AddMixedKinds
BEGIN Serializable
INSERT INTO "Folders" ("Name") VALUES (@p0) RETURNING "Id";  [@p0:String]
INSERT INTO "Tags" ("TagId") VALUES (@p0);  [@p0:String]
INSERT INTO "ArticleTags" ("ArticleId", "TagId") VALUES (@p0, @p1);  [@p0:Int32, @p1:String]
COMMIT
## JoinAddRemove
SELECT "a1"."Id", "a1"."AuthorId", "a1"."Slug", "a1"."Title", "a0"."ArticleId", "a0"."TagId" FROM ( SELECT "a"."Id", "a"."AuthorId", "a"."Slug", "a"."Title" FROM "Articles" AS "a" WHERE "a"."Id" = 1 LIMIT 1 ) AS "a1" LEFT JOIN "ArticleTags" AS "a0" ON "a1"."Id" = "a0"."ArticleId" ORDER BY "a1"."Id", "a0"."ArticleId"  []
BEGIN Serializable
DELETE FROM "ArticleTags" WHERE "ArticleId" = @p0 AND "TagId" = @p1 RETURNING 1;  [@p0:Int32, @p1:String]
INSERT INTO "ArticleTags" ("ArticleId", "TagId") VALUES (@p0, @p1);  [@p0:Int32, @p1:String]
COMMIT
## ChangeOne
SELECT "s"."Id", "s"."Amount", "s"."At", "s"."Code", "s"."Count", "s"."Loose", "s"."Note", "s"."Text" FROM "Samples" AS "s" WHERE "s"."Id" = 1 LIMIT 1  []
UPDATE "Samples" SET "Text" = @p0 WHERE "Id" = @p1 RETURNING 1;  [@p1:Int32, @p0:String]
## ChangeNothing
SELECT "s"."Id", "s"."Amount", "s"."At", "s"."Code", "s"."Count", "s"."Loose", "s"."Note", "s"."Text" FROM "Samples" AS "s" WHERE "s"."Id" = 1 LIMIT 1  []
## AssignSame
SELECT "s"."Id", "s"."Amount", "s"."At", "s"."Code", "s"."Count", "s"."Loose", "s"."Note", "s"."Text" FROM "Samples" AS "s" WHERE "s"."Id" = 1 LIMIT 1  []
## ChangeAndBack
SELECT "s"."Id", "s"."Amount", "s"."At", "s"."Code", "s"."Count", "s"."Loose", "s"."Note", "s"."Text" FROM "Samples" AS "s" WHERE "s"."Id" = 1 LIMIT 1  []
## SetNull
SELECT "s"."Id", "s"."Amount", "s"."At", "s"."Code", "s"."Count", "s"."Loose", "s"."Note", "s"."Text" FROM "Samples" AS "s" WHERE "s"."Id" = 1 LIMIT 1  []
UPDATE "Samples" SET "Note" = @p0 WHERE "Id" = @p1 RETURNING 1;  [@p1:Int32, @p0:String=null]
## MoveByNavigation
SELECT "c"."Id", "c"."ArticleId", "c"."AuthorId", "c"."Body" FROM "Comments" AS "c" WHERE "c"."Id" = 1 LIMIT 1  []
SELECT "a"."Id", "a"."AuthorId", "a"."Slug", "a"."Title" FROM "Articles" AS "a" WHERE "a"."Id" = 2 LIMIT 1  []
UPDATE "Comments" SET "ArticleId" = @p0 WHERE "Id" = @p1 RETURNING 1;  [@p1:Int32, @p0:Int32]
## RemoveOne
SELECT "c"."Id", "c"."ArticleId", "c"."AuthorId", "c"."Body" FROM "Comments" AS "c" WHERE "c"."Id" = 1 LIMIT 1  []
DELETE FROM "Comments" WHERE "Id" = @p0 RETURNING 1;  [@p0:Int32]
## CascadeByDatabase
SELECT "a"."Id", "a"."AuthorId", "a"."Slug", "a"."Title" FROM "Articles" AS "a" WHERE "a"."Id" = 1 LIMIT 1  []
DELETE FROM "Articles" WHERE "Id" = @p0 RETURNING 1;  [@p0:Int32]
## CascadeLoaded
SELECT "a1"."Id", "a1"."AuthorId", "a1"."Slug", "a1"."Title", "c"."Id", "c"."ArticleId", "c"."AuthorId", "c"."Body", "a0"."ArticleId", "a0"."TagId" FROM ( SELECT "a"."Id", "a"."AuthorId", "a"."Slug", "a"."Title" FROM "Articles" AS "a" WHERE "a"."Id" = 1 LIMIT 1 ) AS "a1" LEFT JOIN "Comments" AS "c" ON "a1"."Id" = "c"."ArticleId" LEFT JOIN "ArticleTags" AS "a0" ON "a1"."Id" = "a0"."ArticleId" ORDER BY "a1"."Id", "c"."Id", "a0"."ArticleId"  []
BEGIN Serializable
DELETE FROM "ArticleTags" WHERE "ArticleId" = @p0 AND "TagId" = @p1 RETURNING 1;  [@p0:Int32, @p1:String]
DELETE FROM "ArticleTags" WHERE "ArticleId" = @p0 AND "TagId" = @p1 RETURNING 1;  [@p0:Int32, @p1:String]
DELETE FROM "Comments" WHERE "Id" = @p0 RETURNING 1;  [@p0:Int32]
DELETE FROM "Comments" WHERE "Id" = @p0 RETURNING 1;  [@p0:Int32]
DELETE FROM "Articles" WHERE "Id" = @p0 RETURNING 1;  [@p0:Int32]
COMMIT
## CascadeByClient
SELECT "f0"."Id", "f0"."Name", "e"."Id", "e"."FolderId", "e"."Name" FROM ( SELECT "f"."Id", "f"."Name" FROM "Folders" AS "f" WHERE "f"."Id" = 1 LIMIT 1 ) AS "f0" LEFT JOIN "Entries" AS "e" ON "f0"."Id" = "e"."FolderId" ORDER BY "f0"."Id"  []
BEGIN Serializable
DELETE FROM "Entries" WHERE "Id" = @p0 RETURNING 1;  [@p0:Int32]
DELETE FROM "Entries" WHERE "Id" = @p0 RETURNING 1;  [@p0:Int32]
DELETE FROM "Folders" WHERE "Id" = @p0 RETURNING 1;  [@p0:Int32]
COMMIT
## CascadeClientNotLoaded
SELECT "f"."Id", "f"."Name" FROM "Folders" AS "f" WHERE "f"."Id" = 1 LIMIT 1  []
DELETE FROM "Folders" WHERE "Id" = @p0 RETURNING 1;  [@p0:Int32]
-- SqliteException: SQLite Error 19: 'FOREIGN KEY constraint failed'.
## OptionalChildrenSetNull
SELECT "a0"."Id", "a0"."Email", "a0"."Name", "a0"."Nick", "c"."Id", "c"."ArticleId", "c"."AuthorId", "c"."Body" FROM ( SELECT "a"."Id", "a"."Email", "a"."Name", "a"."Nick" FROM "Authors" AS "a" WHERE "a"."Id" = 3 LIMIT 1 ) AS "a0" LEFT JOIN "Comments" AS "c" ON "a0"."Id" = "c"."AuthorId" ORDER BY "a0"."Id"  []
BEGIN Serializable
UPDATE "Comments" SET "AuthorId" = @p0 WHERE "Id" = @p1 RETURNING 1;  [@p1:Int32, @p0:Int32=null]
DELETE FROM "Authors" WHERE "Id" = @p0 RETURNING 1;  [@p0:Int32]
COMMIT
## RestrictedDelete
SELECT "a"."Id", "a"."Email", "a"."Name", "a"."Nick" FROM "Authors" AS "a" WHERE "a"."Id" = 1 LIMIT 1  []
DELETE FROM "Authors" WHERE "Id" = @p0 RETURNING 1;  [@p0:Int32]
-- SqliteException: SQLite Error 19: 'FOREIGN KEY constraint failed'.
## RestrictedDeleteLoaded
SELECT "a1"."Id", "a1"."Email", "a1"."Name", "a1"."Nick", "a0"."Id", "a0"."AuthorId", "a0"."Slug", "a0"."Title" FROM ( SELECT "a"."Id", "a"."Email", "a"."Name", "a"."Nick" FROM "Authors" AS "a" WHERE "a"."Id" = 1 LIMIT 1 ) AS "a1" LEFT JOIN "Articles" AS "a0" ON "a1"."Id" = "a0"."AuthorId" ORDER BY "a1"."Id"  []
-- InvalidOperationException: The association between entity types 'Author' and 'Article' has been severed, but the relationship is either marked as required or is implicitly required because the foreign key is not nullable. If the dependent/child entity should be deleted when a required relationship is severed, configure the relationship to use cascade deletes. Consider using 'DbContextOptionsBuilder.EnableSensitiveDataLogging' to see the key values.
## OrphanRemoved
SELECT "a0"."Id", "a0"."AuthorId", "a0"."Slug", "a0"."Title", "c"."Id", "c"."ArticleId", "c"."AuthorId", "c"."Body" FROM ( SELECT "a"."Id", "a"."AuthorId", "a"."Slug", "a"."Title" FROM "Articles" AS "a" WHERE "a"."Id" = 1 LIMIT 1 ) AS "a0" LEFT JOIN "Comments" AS "c" ON "a0"."Id" = "c"."ArticleId" ORDER BY "a0"."Id"  []
DELETE FROM "Comments" WHERE "Id" = @p0 RETURNING 1;  [@p0:Int32]
## ChildWithoutParent
INSERT INTO "Comments" ("ArticleId", "AuthorId", "Body") VALUES (@p0, @p1, @p2) RETURNING "Id";  [@p0:Int32, @p1:Int32=null, @p2:String]
-- SqliteException: SQLite Error 19: 'FOREIGN KEY constraint failed'.
## ForeignKeyViolation
INSERT INTO "Articles" ("AuthorId", "Slug", "Title") VALUES (@p0, @p1, @p2) RETURNING "Id";  [@p0:Int32, @p1:String, @p2:String]
-- SqliteException: SQLite Error 19: 'FOREIGN KEY constraint failed'.
## RemoveThenAddSameKey
SELECT "a"."ArticleId", "a"."TagId" FROM "ArticleTags" AS "a" WHERE "a"."ArticleId" = 1 AND "a"."TagId" = 'a' LIMIT 1  []
## AddSameKeyTwice
-- InvalidOperationException: The instance of entity type 'Tag' cannot be tracked because another instance with the same key value for {'TagId'} is already being tracked. When attaching existing entities, ensure that only one entity instance with a given key value is attached. Consider using 'DbContextOptionsBuilder.EnableSensitiveDataLogging' to see the conflicting key values.
## LoadedTwice
SELECT "s"."Id", "s"."Amount", "s"."At", "s"."Code", "s"."Count", "s"."Loose", "s"."Note", "s"."Text" FROM "Samples" AS "s" WHERE "s"."Id" = 1 LIMIT 1  []
SELECT "s"."Id", "s"."Amount", "s"."At", "s"."Code", "s"."Count", "s"."Loose", "s"."Note", "s"."Text" FROM "Samples" AS "s" WHERE "s"."Id" = 1 LIMIT 1  []
UPDATE "Samples" SET "Text" = @p0 WHERE "Id" = @p1 RETURNING 1;  [@p1:Int32, @p0:String]
## QueryAfterChange
SELECT "s"."Id", "s"."Amount", "s"."At", "s"."Code", "s"."Count", "s"."Loose", "s"."Note", "s"."Text" FROM "Samples" AS "s" WHERE "s"."Id" = 1 LIMIT 1  []
SELECT "s"."Id", "s"."Amount", "s"."At", "s"."Code", "s"."Count", "s"."Loose", "s"."Note", "s"."Text" FROM "Samples" AS "s" WHERE "s"."Text" = 'one' LIMIT 1  []
SELECT COUNT(*) FROM "Samples" AS "s" WHERE "s"."Text" = 'unsaved'  []
## NoTrackingChange
SELECT "s"."Id", "s"."Amount", "s"."At", "s"."Code", "s"."Count", "s"."Loose", "s"."Note", "s"."Text" FROM "Samples" AS "s" WHERE "s"."Id" = 1 LIMIT 1  []
## UpdateDetached
UPDATE "Samples" SET "Amount" = @p0, "At" = @p1, "Code" = @p2, "Count" = @p3, "Loose" = @p4, "Note" = @p5, "Text" = @p6 WHERE "Id" = @p7 RETURNING 1;  [@p7:Int32, @p0:Decimal, @p1:DateTime, @p2:String=null, @p3:Int32, @p4:DateTime=null, @p5:String=null, @p6:String]
## UpdateMissing
UPDATE "Samples" SET "Amount" = @p0, "At" = @p1, "Code" = @p2, "Count" = @p3, "Loose" = @p4, "Note" = @p5, "Text" = @p6 WHERE "Id" = @p7 RETURNING 1;  [@p7:Int32, @p0:Decimal, @p1:DateTime, @p2:String=null, @p3:Int32, @p4:DateTime=null, @p5:String=null, @p6:String]
-- DbUpdateConcurrencyException: The database operation was expected to affect 1 row(s), but actually affected 0 row(s); data may have been modified or deleted since entities were loaded. See https://go.microsoft.com/fwlink/?LinkId=527962 for information on understanding and handling optimistic concurrency exceptions.
## UpdateWithoutKey
INSERT INTO "Samples" ("Amount", "At", "Code", "Count", "Loose", "Note", "Text") VALUES (@p0, @p1, @p2, @p3, @p4, @p5, @p6) RETURNING "Id";  [@p0:Decimal, @p1:DateTime, @p2:String=null, @p3:Int32, @p4:DateTime=null, @p5:String=null, @p6:String]
## UpdateTracked
SELECT "s"."Id", "s"."Amount", "s"."At", "s"."Code", "s"."Count", "s"."Loose", "s"."Note", "s"."Text" FROM "Samples" AS "s" WHERE "s"."Id" = 1 LIMIT 1  []
UPDATE "Samples" SET "Amount" = @p0, "At" = @p1, "Code" = @p2, "Count" = @p3, "Loose" = @p4, "Note" = @p5, "Text" = @p6 WHERE "Id" = @p7 RETURNING 1;  [@p7:Int32, @p0:Decimal, @p1:DateTime, @p2:String=null, @p3:Int32, @p4:DateTime=null, @p5:String, @p6:String]
## AttachThenChange
UPDATE "Samples" SET "Count" = @p0 WHERE "Id" = @p1 RETURNING 1;  [@p1:Int32, @p0:Int32]
## TwoSaves
INSERT INTO "Samples" ("Amount", "At", "Code", "Count", "Loose", "Note", "Text") VALUES (@p0, @p1, @p2, @p3, @p4, @p5, @p6) RETURNING "Id";  [@p0:Decimal, @p1:DateTime, @p2:String=null, @p3:Int32, @p4:DateTime=null, @p5:String=null, @p6:String]
UPDATE "Samples" SET "Count" = @p0 WHERE "Id" = @p1 RETURNING 1;  [@p1:Int32, @p0:Int32]
## FailHalfway
BEGIN Serializable
INSERT INTO "Authors" ("Email", "Name", "Nick") VALUES (@p0, @p1, @p2) RETURNING "Id";  [@p0:String, @p1:String, @p2:String=null]
INSERT INTO "Authors" ("Email", "Name", "Nick") VALUES (@p0, @p1, @p2) RETURNING "Id";  [@p0:String, @p1:String, @p2:String=null]
-- SqliteException: SQLite Error 19: 'UNIQUE constraint failed: Authors.Email'.
## SaveAgainAfterFailure
BEGIN Serializable
INSERT INTO "Authors" ("Email", "Name", "Nick") VALUES (@p0, @p1, @p2) RETURNING "Id";  [@p0:String, @p1:String, @p2:String=null]
INSERT INTO "Authors" ("Email", "Name", "Nick") VALUES (@p0, @p1, @p2) RETURNING "Id";  [@p0:String, @p1:String, @p2:String=null]
INSERT INTO "Authors" ("Email", "Name", "Nick") VALUES (@p0, @p1, @p2) RETURNING "Id";  [@p0:String, @p1:String, @p2:String=null]
## OtherChangesOtherColumn
SELECT "s"."Id", "s"."Amount", "s"."At", "s"."Code", "s"."Count", "s"."Loose", "s"."Note", "s"."Text" FROM "Samples" AS "s" WHERE "s"."Id" = 1 LIMIT 1  []
UPDATE "Samples" SET "Text" = @p0 WHERE "Id" = @p1 RETURNING 1;  [@p1:Int32, @p0:String]
## OtherChangesSameColumn
SELECT "s"."Id", "s"."Amount", "s"."At", "s"."Code", "s"."Count", "s"."Loose", "s"."Note", "s"."Text" FROM "Samples" AS "s" WHERE "s"."Id" = 1 LIMIT 1  []
UPDATE "Samples" SET "Text" = @p0 WHERE "Id" = @p1 RETURNING 1;  [@p1:Int32, @p0:String]
## OtherDeletesThenUpdate
SELECT "s"."Id", "s"."Amount", "s"."At", "s"."Code", "s"."Count", "s"."Loose", "s"."Note", "s"."Text" FROM "Samples" AS "s" WHERE "s"."Id" = 1 LIMIT 1  []
UPDATE "Samples" SET "Text" = @p0 WHERE "Id" = @p1 RETURNING 1;  [@p1:Int32, @p0:String]
-- DbUpdateConcurrencyException: The database operation was expected to affect 1 row(s), but actually affected 0 row(s); data may have been modified or deleted since entities were loaded. See https://go.microsoft.com/fwlink/?LinkId=527962 for information on understanding and handling optimistic concurrency exceptions.
## OtherDeletesThenDelete
SELECT "s"."Id", "s"."Amount", "s"."At", "s"."Code", "s"."Count", "s"."Loose", "s"."Note", "s"."Text" FROM "Samples" AS "s" WHERE "s"."Id" = 1 LIMIT 1  []
DELETE FROM "Samples" WHERE "Id" = @p0 RETURNING 1;  [@p0:Int32]
-- DbUpdateConcurrencyException: The database operation was expected to affect 1 row(s), but actually affected 0 row(s); data may have been modified or deleted since entities were loaded. See https://go.microsoft.com/fwlink/?LinkId=527962 for information on understanding and handling optimistic concurrency exceptions.
## TokenUpdate
SELECT "t"."Id", "t"."Priority", "t"."Title", "t"."Version" FROM "Tickets" AS "t" WHERE "t"."Id" = 1 LIMIT 1  []
UPDATE "Tickets" SET "Priority" = @p0, "Version" = @p1 WHERE "Id" = @p2 AND "Version" = @p3 RETURNING 1;  [@p2:Int32, @p0:Int32, @p1:Int32, @p3:Int32]
## TokenConflict
SELECT "t"."Id", "t"."Priority", "t"."Title", "t"."Version" FROM "Tickets" AS "t" WHERE "t"."Id" = 1 LIMIT 1  []
UPDATE "Tickets" SET "Priority" = @p0 WHERE "Id" = @p1 AND "Version" = @p2 RETURNING 1;  [@p1:Int32, @p0:Int32, @p2:Int32]
-- DbUpdateConcurrencyException: The database operation was expected to affect 1 row(s), but actually affected 0 row(s); data may have been modified or deleted since entities were loaded. See https://go.microsoft.com/fwlink/?LinkId=527962 for information on understanding and handling optimistic concurrency exceptions.
## TransactionCommit
BEGIN Serializable
SAVEPOINT
INSERT INTO "Folders" ("Name") VALUES (@p0) RETURNING "Id";  [@p0:String]
RELEASE SAVEPOINT
SAVEPOINT
INSERT INTO "Entries" ("FolderId", "Name") VALUES (@p0, @p1) RETURNING "Id";  [@p0:Int32, @p1:String]
RELEASE SAVEPOINT
COMMIT
## TransactionRollback
BEGIN Serializable
SAVEPOINT
INSERT INTO "Folders" ("Name") VALUES (@p0) RETURNING "Id";  [@p0:String]
RELEASE SAVEPOINT
ROLLBACK
## ThrowAfterSave
BEGIN Serializable
SAVEPOINT
INSERT INTO "Folders" ("Name") VALUES (@p0) RETURNING "Id";  [@p0:String]
RELEASE SAVEPOINT
-- InvalidOperationException: stop
## ReadAfterSaveInTransaction
BEGIN Serializable
SELECT COUNT(*) FROM "Folders" AS "f"  []
SAVEPOINT
INSERT INTO "Folders" ("Name") VALUES (@p0) RETURNING "Id";  [@p0:String]
RELEASE SAVEPOINT
SELECT COUNT(*) FROM "Folders" AS "f"  []
ROLLBACK
SELECT COUNT(*) FROM "Folders" AS "f"  []
## FailInsideTransaction
BEGIN Serializable
SAVEPOINT
INSERT INTO "Folders" ("Name") VALUES (@p0) RETURNING "Id";  [@p0:String]
RELEASE SAVEPOINT
SAVEPOINT
INSERT INTO "Authors" ("Email", "Name", "Nick") VALUES (@p0, @p1, @p2) RETURNING "Id";  [@p0:String, @p1:String, @p2:String=null]
ROLLBACK TO SAVEPOINT
RELEASE SAVEPOINT
COMMIT
SELECT COUNT(*) FROM "Folders" AS "f"  []
## BulkUpdate
SELECT "s"."Id", "s"."Amount", "s"."At", "s"."Code", "s"."Count", "s"."Loose", "s"."Note", "s"."Text" FROM "Samples" AS "s" WHERE "s"."Id" = 1 LIMIT 1  []
UPDATE "Samples" AS "s" SET "Text" = @p, "Count" = "s"."Count" + 1 WHERE "s"."Id" <= 2  [@p:String]
SELECT "s"."Id", "s"."Amount", "s"."At", "s"."Code", "s"."Count", "s"."Loose", "s"."Note", "s"."Text" FROM "Samples" AS "s" WHERE "s"."Id" = 1 LIMIT 1  []
## BulkDelete
DELETE FROM "Articles" AS "a" WHERE "a"."Id" = 1  []
## DefaultsFromDatabase
INSERT INTO "Gadgets" ("Name") VALUES (@p0) RETURNING "Id", "Made", "Qty", "Status", "Total";  [@p0:String]
## DefaultOverridden
INSERT INTO "Gadgets" ("Name", "Status") VALUES (@p0, @p1) RETURNING "Id", "Made", "Qty", "Total";  [@p0:String, @p1:String]
## ComputedAfterUpdate
SELECT "g"."Id", "g"."Made", "g"."Name", "g"."Qty", "g"."Status", "g"."Total" FROM "Gadgets" AS "g" WHERE "g"."Id" = 1 LIMIT 1  []
UPDATE "Gadgets" SET "Qty" = @p0 WHERE "Id" = @p1 RETURNING "Total";  [@p1:Int32, @p0:Int32]
## TooLong
SELECT "s"."Id", "s"."Amount", "s"."At", "s"."Code", "s"."Count", "s"."Loose", "s"."Note", "s"."Text" FROM "Samples" AS "s" WHERE "s"."Id" = 1 LIMIT 1  []
UPDATE "Samples" SET "Code" = @p0 WHERE "Id" = @p1 RETURNING 1;  [@p1:Int32, @p0:String]
## DecimalRounding
INSERT INTO "Samples" ("Amount", "At", "Code", "Count", "Loose", "Note", "Text") VALUES (@p0, @p1, @p2, @p3, @p4, @p5, @p6) RETURNING "Id";  [@p0:Decimal, @p1:DateTime, @p2:String=null, @p3:Int32, @p4:DateTime=null, @p5:String=null, @p6:String]
## DecimalScale
SELECT "s"."Id", "s"."Amount", "s"."At", "s"."Code", "s"."Count", "s"."Loose", "s"."Note", "s"."Text" FROM "Samples" AS "s" WHERE "s"."Id" = 1 LIMIT 1  []
## DateUtc
INSERT INTO "Samples" ("Amount", "At", "Code", "Count", "Loose", "Note", "Text") VALUES (@p0, @p1, @p2, @p3, @p4, @p5, @p6) RETURNING "Id";  [@p0:Decimal, @p1:DateTime, @p2:String=null, @p3:Int32, @p4:DateTime=null, @p5:String=null, @p6:String]
## DateUnspecified
INSERT INTO "Samples" ("Amount", "At", "Code", "Count", "Loose", "Note", "Text") VALUES (@p0, @p1, @p2, @p3, @p4, @p5, @p6) RETURNING "Id";  [@p0:Decimal, @p1:DateTime, @p2:String=null, @p3:Int32, @p4:DateTime=null, @p5:String=null, @p6:String]
## NullAndEmpty
BEGIN Serializable
INSERT INTO "Samples" ("Amount", "At", "Code", "Count", "Loose", "Note", "Text") VALUES (@p0, @p1, @p2, @p3, @p4, @p5, @p6) RETURNING "Id";  [@p0:Decimal, @p1:DateTime, @p2:String=null, @p3:Int32, @p4:DateTime=null, @p5:String, @p6:String]
INSERT INTO "Samples" ("Amount", "At", "Code", "Count", "Loose", "Note", "Text") VALUES (@p0, @p1, @p2, @p3, @p4, @p5, @p6) RETURNING "Id";  [@p0:Decimal, @p1:DateTime, @p2:String=null, @p3:Int32, @p4:DateTime=null, @p5:String=null, @p6:String]
COMMIT
SELECT COUNT(*) FROM "Samples" AS "s" WHERE "s"."Note" IS NULL  []
SELECT COUNT(*) FROM "Samples" AS "s" WHERE "s"."Note" = ''  []
## NonLatin
INSERT INTO "Samples" ("Amount", "At", "Code", "Count", "Loose", "Note", "Text") VALUES (@p0, @p1, @p2, @p3, @p4, @p5, @p6) RETURNING "Id";  [@p0:Decimal, @p1:DateTime, @p2:String=null, @p3:Int32, @p4:DateTime=null, @p5:String=null, @p6:String]
## OverrideSaves
INSERT INTO "Persons" ("Email", "Phone", "Username") VALUES (@p0, @p1, @p2) RETURNING "Id";  [@p0:String, @p1:String, @p2:String]
## UniqueMapped
INSERT INTO "Persons" ("Email", "Phone", "Username") VALUES (@p0, @p1, @p2) RETURNING "Id";  [@p0:String, @p1:String, @p2:String]
## UniqueMappedOnUpdate
INSERT INTO "Persons" ("Email", "Phone", "Username") VALUES (@p0, @p1, @p2) RETURNING "Id";  [@p0:String, @p1:String, @p2:String]
SELECT "p"."Id", "p"."Email", "p"."Phone", "p"."Username" FROM "Persons" AS "p" WHERE "p"."Username" = 'bob' LIMIT 1  []
UPDATE "Persons" SET "Username" = @p0 WHERE "Id" = @p1 RETURNING 1;  [@p1:Int32, @p0:String]
## UniqueNotMapped
INSERT INTO "Persons" ("Email", "Phone", "Username") VALUES (@p0, @p1, @p2) RETURNING "Id";  [@p0:String, @p1:String, @p2:String]
-- SqliteException: SQLite Error 19: 'UNIQUE constraint failed: Persons.Phone'.
## AuditAdd
INSERT INTO "TodoItems" ("Created", "CreatedBy", "Done", "LastModified", "LastModifiedBy", "Title") VALUES (@p0, @p1, @p2, @p3, @p4, @p5) RETURNING "Id";  [@p0:DateTime, @p1:String, @p2:Boolean, @p3:DateTime, @p4:String, @p5:String]
## AuditUpdate
SELECT "t"."Id", "t"."Created", "t"."CreatedBy", "t"."Done", "t"."LastModified", "t"."LastModifiedBy", "t"."Title" FROM "TodoItems" AS "t" WHERE "t"."Id" = 1 LIMIT 1  []
UPDATE "TodoItems" SET "Done" = @p0, "LastModified" = @p1, "LastModifiedBy" = @p2 WHERE "Id" = @p3 RETURNING 1;  [@p3:Int32, @p0:Boolean, @p1:DateTime, @p2:String]
## AuditNoChange
SELECT "t"."Id", "t"."Created", "t"."CreatedBy", "t"."Done", "t"."LastModified", "t"."LastModifiedBy", "t"."Title" FROM "TodoItems" AS "t" WHERE "t"."Id" = 1 LIMIT 1  []
## EventBeforeSave
BEGIN Serializable
INSERT INTO "EventLogs" ("Name") VALUES (@p0) RETURNING "Id";  [@p0:String]
INSERT INTO "TodoItems" ("Created", "CreatedBy", "Done", "LastModified", "LastModifiedBy", "Title") VALUES (@p0, @p1, @p2, @p3, @p4, @p5) RETURNING "Id";  [@p0:DateTime, @p1:String, @p2:Boolean, @p3:DateTime, @p4:String, @p5:String]
COMMIT
## EventBeforeSaveFails
-- InvalidOperationException: handler failed
## EventAfterSave
INSERT INTO "Orders" ("Buyer") VALUES (@p0) RETURNING "Id";  [@p0:String]
INSERT INTO "Outbox" ("Text") VALUES (@p0) RETURNING "Id";  [@p0:String]
## EventAfterSaveFails
INSERT INTO "Orders" ("Buyer") VALUES (@p0) RETURNING "Id";  [@p0:String]
-- InvalidOperationException: handler failed
