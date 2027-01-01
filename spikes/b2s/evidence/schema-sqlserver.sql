CREATE TABLE [Persons] (
    [PersonId] int NOT NULL IDENTITY,
    [Username] nvarchar(256) NULL,
    [Email] nvarchar(320) NULL,
    [Bio] nvarchar(max) NULL,
    [Image] nvarchar(max) NULL,
    [Hash] varbinary(max) NOT NULL,
    [Salt] varbinary(max) NOT NULL,
    CONSTRAINT [PK_Persons] PRIMARY KEY ([PersonId])
);
GO


CREATE TABLE [Samples] (
    [SampleId] int NOT NULL IDENTITY,
    [Code] nvarchar(64) NOT NULL,
    [Amount] decimal(18,2) NOT NULL,
    [Extra] decimal(18,2) NULL,
    [Legacy] datetime NOT NULL,
    [Precise] datetime2 NOT NULL,
    [Zoned] datetimeoffset NOT NULL,
    [Ref] uniqueidentifier NOT NULL,
    [Active] bit NOT NULL,
    [Kind] int NOT NULL,
    [LongText] nvarchar(max) NOT NULL,
    [Title] nvarchar(max) NOT NULL,
    [Note] nvarchar(max) NULL,
    CONSTRAINT [PK_Samples] PRIMARY KEY ([SampleId])
);
GO


CREATE TABLE [Tags] (
    [TagId] nvarchar(450) NOT NULL,
    CONSTRAINT [PK_Tags] PRIMARY KEY ([TagId])
);
GO


CREATE TABLE [Articles] (
    [ArticleId] int NOT NULL IDENTITY,
    [Slug] nvarchar(450) NULL,
    [Title] nvarchar(max) NULL,
    [Description] nvarchar(max) NULL,
    [Body] nvarchar(max) NULL,
    [AuthorPersonId] int NULL,
    [CreatedAt] datetime2 NOT NULL,
    [UpdatedAt] datetime2 NOT NULL,
    CONSTRAINT [PK_Articles] PRIMARY KEY ([ArticleId]),
    CONSTRAINT [FK_Articles_Persons_AuthorPersonId] FOREIGN KEY ([AuthorPersonId]) REFERENCES [Persons] ([PersonId])
);
GO


CREATE TABLE [FollowedPeople] (
    [ObserverId] int NOT NULL,
    [TargetId] int NOT NULL,
    CONSTRAINT [PK_FollowedPeople] PRIMARY KEY ([ObserverId], [TargetId]),
    CONSTRAINT [FK_FollowedPeople_Persons_ObserverId] FOREIGN KEY ([ObserverId]) REFERENCES [Persons] ([PersonId]) ON DELETE NO ACTION,
    CONSTRAINT [FK_FollowedPeople_Persons_TargetId] FOREIGN KEY ([TargetId]) REFERENCES [Persons] ([PersonId]) ON DELETE NO ACTION
);
GO


CREATE TABLE [ArticleFavorites] (
    [ArticleId] int NOT NULL,
    [PersonId] int NOT NULL,
    CONSTRAINT [PK_ArticleFavorites] PRIMARY KEY ([ArticleId], [PersonId]),
    CONSTRAINT [FK_ArticleFavorites_Articles_ArticleId] FOREIGN KEY ([ArticleId]) REFERENCES [Articles] ([ArticleId]) ON DELETE CASCADE,
    CONSTRAINT [FK_ArticleFavorites_Persons_PersonId] FOREIGN KEY ([PersonId]) REFERENCES [Persons] ([PersonId]) ON DELETE CASCADE
);
GO


CREATE TABLE [ArticleTags] (
    [ArticleId] int NOT NULL,
    [TagId] nvarchar(450) NOT NULL,
    CONSTRAINT [PK_ArticleTags] PRIMARY KEY ([ArticleId], [TagId]),
    CONSTRAINT [FK_ArticleTags_Articles_ArticleId] FOREIGN KEY ([ArticleId]) REFERENCES [Articles] ([ArticleId]) ON DELETE CASCADE,
    CONSTRAINT [FK_ArticleTags_Tags_TagId] FOREIGN KEY ([TagId]) REFERENCES [Tags] ([TagId]) ON DELETE CASCADE
);
GO


CREATE TABLE [Comments] (
    [CommentId] int NOT NULL IDENTITY,
    [Body] nvarchar(max) NULL,
    [AuthorId] int NOT NULL,
    [ArticleId] int NOT NULL,
    [CreatedAt] datetime2 NOT NULL,
    [UpdatedAt] datetime2 NOT NULL,
    CONSTRAINT [PK_Comments] PRIMARY KEY ([CommentId]),
    CONSTRAINT [FK_Comments_Articles_ArticleId] FOREIGN KEY ([ArticleId]) REFERENCES [Articles] ([ArticleId]) ON DELETE CASCADE,
    CONSTRAINT [FK_Comments_Persons_AuthorId] FOREIGN KEY ([AuthorId]) REFERENCES [Persons] ([PersonId]) ON DELETE CASCADE
);
GO


CREATE INDEX [IX_ArticleFavorites_PersonId] ON [ArticleFavorites] ([PersonId]);
GO


CREATE INDEX [IX_Articles_AuthorPersonId] ON [Articles] ([AuthorPersonId]);
GO


CREATE UNIQUE INDEX [IX_Articles_Slug] ON [Articles] ([Slug]) WHERE [Slug] IS NOT NULL;
GO


CREATE INDEX [IX_ArticleTags_TagId] ON [ArticleTags] ([TagId]);
GO


CREATE INDEX [IX_Comments_ArticleId] ON [Comments] ([ArticleId]);
GO


CREATE INDEX [IX_Comments_AuthorId] ON [Comments] ([AuthorId]);
GO


CREATE INDEX [IX_FollowedPeople_TargetId] ON [FollowedPeople] ([TargetId]);
GO


CREATE UNIQUE INDEX [IX_Persons_Email] ON [Persons] ([Email]) WHERE [Email] IS NOT NULL;
GO


CREATE UNIQUE INDEX [IX_Persons_Username] ON [Persons] ([Username]) WHERE [Username] IS NOT NULL;
GO


CREATE UNIQUE INDEX [IX_Samples_Code] ON [Samples] ([Code]);
GO


