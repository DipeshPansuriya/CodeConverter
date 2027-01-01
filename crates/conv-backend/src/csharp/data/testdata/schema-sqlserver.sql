IF SCHEMA_ID(N'hall') IS NULL EXEC(N'CREATE SCHEMA [hall];');
GO


CREATE TABLE [Nodes] (
    [Id] bigint NOT NULL IDENTITY,
    [ParentId] bigint NULL,
    [Slug] nvarchar(450) NOT NULL,
    CONSTRAINT [PK_Nodes] PRIMARY KEY ([Id]),
    CONSTRAINT [AK_Nodes_Slug] UNIQUE ([Slug]),
    CONSTRAINT [FK_Nodes_Nodes_ParentId] FOREIGN KEY ([ParentId]) REFERENCES [Nodes] ([Id])
);
GO


CREATE TABLE [shop_customer] (
    [Id] int NOT NULL IDENTITY,
    [Code] nvarchar(450) NOT NULL,
    [full_name] nvarchar(120) NOT NULL,
    [Phone] varchar(20) NULL,
    [Email] nvarchar(max) NOT NULL,
    [Grade] int NOT NULL,
    [Second] int NULL,
    [Text] nvarchar(max) NOT NULL,
    [Home_Street] nvarchar(80) NOT NULL,
    [Home_Zip] nvarchar(max) NULL,
    [Home_Floor] int NOT NULL,
    [Work_Street] nvarchar(max) NULL,
    [Work_Zip] nvarchar(max) NULL,
    [Work_Floor] int NULL,
    CONSTRAINT [PK_shop_customer] PRIMARY KEY ([Id])
);
GO


CREATE TABLE [Orders] (
    [Key] uniqueidentifier NOT NULL,
    [BuyerId] int NOT NULL,
    [Sum] decimal(10,3) NOT NULL,
    [Tax] decimal(9,4) NOT NULL,
    [At] datetime2 NOT NULL,
    CONSTRAINT [PK_Orders] PRIMARY KEY ([Key]),
    CONSTRAINT [FK_Orders_shop_customer_BuyerId] FOREIGN KEY ([BuyerId]) REFERENCES [shop_customer] ([Id]) ON DELETE CASCADE
);
GO


CREATE TABLE [Profile] (
    [ProfileId] bigint NOT NULL IDENTITY,
    [CustomerId] int NOT NULL,
    [Ratio] real NOT NULL,
    [Score] float NOT NULL,
    [Small] smallint NOT NULL,
    [Tiny] tinyint NOT NULL,
    [Born] date NOT NULL,
    [Wake] time NOT NULL,
    [Length] time NOT NULL,
    [Seen] datetimeoffset NOT NULL,
    [Picture] varbinary(max) NULL,
    CONSTRAINT [PK_Profile] PRIMARY KEY ([ProfileId]),
    CONSTRAINT [FK_Profile_shop_customer_CustomerId] FOREIGN KEY ([CustomerId]) REFERENCES [shop_customer] ([Id]) ON DELETE CASCADE
);
GO


CREATE TABLE [hall].[Seats] (
    [Row] int NOT NULL,
    [Letter] nvarchar(2) NOT NULL,
    [HolderId] int NULL,
    CONSTRAINT [PK_Seats] PRIMARY KEY ([Row], [Letter]),
    CONSTRAINT [FK_Seats_shop_customer_HolderId] FOREIGN KEY ([HolderId]) REFERENCES [shop_customer] ([Id]) ON DELETE SET NULL
);
GO


CREATE TABLE [Line] (
    [Id] int NOT NULL IDENTITY,
    [Sku] nvarchar(40) NOT NULL,
    [Units] int NOT NULL,
    [Sent] bit NOT NULL,
    [OrderKey] uniqueidentifier NULL,
    CONSTRAINT [PK_Line] PRIMARY KEY ([Id]),
    CONSTRAINT [FK_Line_Orders_OrderKey] FOREIGN KEY ([OrderKey]) REFERENCES [Orders] ([Key])
);
GO


CREATE INDEX [IX_Line_OrderKey] ON [Line] ([OrderKey]);
GO


CREATE INDEX [IX_Nodes_ParentId] ON [Nodes] ([ParentId]);
GO


CREATE INDEX [IX_Orders_BuyerId] ON [Orders] ([BuyerId]);
GO


CREATE UNIQUE INDEX [IX_Profile_CustomerId] ON [Profile] ([CustomerId]);
GO


CREATE INDEX [IX_Seats_HolderId] ON [hall].[Seats] ([HolderId]);
GO


CREATE UNIQUE INDEX [IX_shop_customer_Code] ON [shop_customer] ([Code]);
GO


