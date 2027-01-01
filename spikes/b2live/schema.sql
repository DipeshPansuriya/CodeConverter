-- Tables of RealWorld's SQLite database, as EF Core 10 makes them for the model: dumped from
-- spikes/b2wr/rw2966/judge (EnsureCreated), without its write-log triggers. Same tables, keys and
-- indexes as RealWorld's Infrastructure/Migrations/Sqlite (InitialSchema, UniqueIdentities).
PRAGMA journal_mode = wal;
CREATE TABLE "Persons" (
    "PersonId" INTEGER NOT NULL CONSTRAINT "PK_Persons" PRIMARY KEY AUTOINCREMENT,
    "Username" TEXT NULL,
    "Email" TEXT NULL,
    "Bio" TEXT NULL,
    "Image" TEXT NULL,
    "Hash" BLOB NOT NULL,
    "Salt" BLOB NOT NULL
);
CREATE TABLE "Tags" (
    "TagId" TEXT NOT NULL CONSTRAINT "PK_Tags" PRIMARY KEY
);
CREATE TABLE "Articles" (
    "ArticleId" INTEGER NOT NULL CONSTRAINT "PK_Articles" PRIMARY KEY AUTOINCREMENT,
    "Slug" TEXT NULL,
    "Title" TEXT NULL,
    "Description" TEXT NULL,
    "Body" TEXT NULL,
    "AuthorPersonId" INTEGER NULL,
    "CreatedAt" TEXT NOT NULL,
    "UpdatedAt" TEXT NOT NULL,
    CONSTRAINT "FK_Articles_Persons_AuthorPersonId" FOREIGN KEY ("AuthorPersonId") REFERENCES "Persons" ("PersonId")
);
CREATE TABLE "FollowedPeople" (
    "ObserverId" INTEGER NOT NULL,
    "TargetId" INTEGER NOT NULL,
    CONSTRAINT "PK_FollowedPeople" PRIMARY KEY ("ObserverId", "TargetId"),
    CONSTRAINT "FK_FollowedPeople_Persons_ObserverId" FOREIGN KEY ("ObserverId") REFERENCES "Persons" ("PersonId") ON DELETE RESTRICT,
    CONSTRAINT "FK_FollowedPeople_Persons_TargetId" FOREIGN KEY ("TargetId") REFERENCES "Persons" ("PersonId") ON DELETE RESTRICT
);
CREATE TABLE "ArticleFavorites" (
    "ArticleId" INTEGER NOT NULL,
    "PersonId" INTEGER NOT NULL,
    CONSTRAINT "PK_ArticleFavorites" PRIMARY KEY ("ArticleId", "PersonId"),
    CONSTRAINT "FK_ArticleFavorites_Articles_ArticleId" FOREIGN KEY ("ArticleId") REFERENCES "Articles" ("ArticleId") ON DELETE CASCADE,
    CONSTRAINT "FK_ArticleFavorites_Persons_PersonId" FOREIGN KEY ("PersonId") REFERENCES "Persons" ("PersonId") ON DELETE CASCADE
);
CREATE TABLE "ArticleTags" (
    "ArticleId" INTEGER NOT NULL,
    "TagId" TEXT NOT NULL,
    CONSTRAINT "PK_ArticleTags" PRIMARY KEY ("ArticleId", "TagId"),
    CONSTRAINT "FK_ArticleTags_Articles_ArticleId" FOREIGN KEY ("ArticleId") REFERENCES "Articles" ("ArticleId") ON DELETE CASCADE,
    CONSTRAINT "FK_ArticleTags_Tags_TagId" FOREIGN KEY ("TagId") REFERENCES "Tags" ("TagId") ON DELETE CASCADE
);
CREATE TABLE "Comments" (
    "CommentId" INTEGER NOT NULL CONSTRAINT "PK_Comments" PRIMARY KEY AUTOINCREMENT,
    "Body" TEXT NULL,
    "AuthorId" INTEGER NOT NULL,
    "ArticleId" INTEGER NOT NULL,
    "CreatedAt" TEXT NOT NULL,
    "UpdatedAt" TEXT NOT NULL,
    CONSTRAINT "FK_Comments_Articles_ArticleId" FOREIGN KEY ("ArticleId") REFERENCES "Articles" ("ArticleId") ON DELETE CASCADE,
    CONSTRAINT "FK_Comments_Persons_AuthorId" FOREIGN KEY ("AuthorId") REFERENCES "Persons" ("PersonId") ON DELETE CASCADE
);
CREATE INDEX "IX_ArticleFavorites_PersonId" ON "ArticleFavorites" ("PersonId");
CREATE INDEX "IX_Articles_AuthorPersonId" ON "Articles" ("AuthorPersonId");
CREATE UNIQUE INDEX "IX_Articles_Slug" ON "Articles" ("Slug");
CREATE INDEX "IX_ArticleTags_TagId" ON "ArticleTags" ("TagId");
CREATE INDEX "IX_Comments_ArticleId" ON "Comments" ("ArticleId");
CREATE INDEX "IX_Comments_AuthorId" ON "Comments" ("AuthorId");
CREATE INDEX "IX_FollowedPeople_TargetId" ON "FollowedPeople" ("TargetId");
CREATE UNIQUE INDEX "IX_Persons_Email" ON "Persons" ("Email");
CREATE UNIQUE INDEX "IX_Persons_Username" ON "Persons" ("Username");
