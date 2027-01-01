-- RealWorld's SQL Server tables as its own migrations make them (Infrastructure/Migrations/SqlServer,
-- InitialSchema and UniqueIdentities), written out by hand. Same types, keys, indexes and collation.
IF OBJECT_ID('Persons') IS NULL
BEGIN
CREATE TABLE Persons (PersonId int IDENTITY NOT NULL CONSTRAINT PK_Persons PRIMARY KEY,
    Username nvarchar(256) NULL, Email nvarchar(320) NULL, Bio nvarchar(max) NULL, Image nvarchar(max) NULL,
    Hash varbinary(max) NOT NULL, Salt varbinary(max) NOT NULL);
CREATE TABLE Tags (TagId nvarchar(450) NOT NULL CONSTRAINT PK_Tags PRIMARY KEY);
CREATE TABLE Articles (ArticleId int IDENTITY NOT NULL CONSTRAINT PK_Articles PRIMARY KEY,
    Slug nvarchar(450) NULL, Title nvarchar(max) NULL, Description nvarchar(max) NULL, Body nvarchar(max) NULL,
    AuthorPersonId int NULL CONSTRAINT FK_Articles_Persons_AuthorPersonId REFERENCES Persons (PersonId),
    CreatedAt datetime2 NOT NULL, UpdatedAt datetime2 NOT NULL);
CREATE TABLE FollowedPeople (
    ObserverId int NOT NULL CONSTRAINT FK_FollowedPeople_Persons_ObserverId REFERENCES Persons (PersonId),
    TargetId int NOT NULL CONSTRAINT FK_FollowedPeople_Persons_TargetId REFERENCES Persons (PersonId),
    CONSTRAINT PK_FollowedPeople PRIMARY KEY (ObserverId, TargetId));
CREATE TABLE ArticleFavorites (
    ArticleId int NOT NULL CONSTRAINT FK_ArticleFavorites_Articles_ArticleId REFERENCES Articles (ArticleId) ON DELETE CASCADE,
    PersonId int NOT NULL CONSTRAINT FK_ArticleFavorites_Persons_PersonId REFERENCES Persons (PersonId) ON DELETE CASCADE,
    CONSTRAINT PK_ArticleFavorites PRIMARY KEY (ArticleId, PersonId));
CREATE TABLE ArticleTags (
    ArticleId int NOT NULL CONSTRAINT FK_ArticleTags_Articles_ArticleId REFERENCES Articles (ArticleId) ON DELETE CASCADE,
    TagId nvarchar(450) NOT NULL CONSTRAINT FK_ArticleTags_Tags_TagId REFERENCES Tags (TagId) ON DELETE CASCADE,
    CONSTRAINT PK_ArticleTags PRIMARY KEY (ArticleId, TagId));
CREATE TABLE Comments (CommentId int IDENTITY NOT NULL CONSTRAINT PK_Comments PRIMARY KEY,
    Body nvarchar(max) NULL,
    AuthorId int NOT NULL CONSTRAINT FK_Comments_Persons_AuthorId REFERENCES Persons (PersonId) ON DELETE CASCADE,
    ArticleId int NOT NULL CONSTRAINT FK_Comments_Articles_ArticleId REFERENCES Articles (ArticleId) ON DELETE CASCADE,
    CreatedAt datetime2 NOT NULL, UpdatedAt datetime2 NOT NULL);
CREATE INDEX IX_ArticleFavorites_PersonId ON ArticleFavorites (PersonId);
CREATE INDEX IX_Articles_AuthorPersonId ON Articles (AuthorPersonId);
CREATE INDEX IX_ArticleTags_TagId ON ArticleTags (TagId);
CREATE INDEX IX_Comments_ArticleId ON Comments (ArticleId);
CREATE INDEX IX_Comments_AuthorId ON Comments (AuthorId);
CREATE INDEX IX_FollowedPeople_TargetId ON FollowedPeople (TargetId);
CREATE UNIQUE INDEX IX_Persons_Email ON Persons (Email) WHERE Email IS NOT NULL;
CREATE UNIQUE INDEX IX_Persons_Username ON Persons (Username) WHERE Username IS NOT NULL;
CREATE UNIQUE INDEX IX_Articles_Slug ON Articles (Slug) WHERE Slug IS NOT NULL;
END
