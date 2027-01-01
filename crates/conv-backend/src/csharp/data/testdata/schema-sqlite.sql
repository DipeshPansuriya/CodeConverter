CREATE TABLE "Nodes" (
    "Id" INTEGER NOT NULL CONSTRAINT "PK_Nodes" PRIMARY KEY AUTOINCREMENT,
    "ParentId" INTEGER NULL,
    "Slug" TEXT NOT NULL,
    CONSTRAINT "AK_Nodes_Slug" UNIQUE ("Slug"),
    CONSTRAINT "FK_Nodes_Nodes_ParentId" FOREIGN KEY ("ParentId") REFERENCES "Nodes" ("Id")
);


CREATE TABLE "shop_customer" (
    "Id" INTEGER NOT NULL CONSTRAINT "PK_shop_customer" PRIMARY KEY AUTOINCREMENT,
    "Code" TEXT NOT NULL,
    "full_name" TEXT NOT NULL,
    "Phone" TEXT NULL,
    "Email" TEXT NOT NULL,
    "Grade" INTEGER NOT NULL,
    "Second" INTEGER NULL,
    "Text" TEXT NOT NULL,
    "Home_Street" TEXT NOT NULL,
    "Home_Zip" TEXT NULL,
    "Home_Floor" INTEGER NOT NULL,
    "Work_Street" TEXT NULL,
    "Work_Zip" TEXT NULL,
    "Work_Floor" INTEGER NULL
);


CREATE TABLE "Orders" (
    "Key" TEXT NOT NULL CONSTRAINT "PK_Orders" PRIMARY KEY,
    "BuyerId" INTEGER NOT NULL,
    "Sum" TEXT NOT NULL,
    "Tax" decimal(9,4) NOT NULL,
    "At" TEXT NOT NULL,
    CONSTRAINT "FK_Orders_shop_customer_BuyerId" FOREIGN KEY ("BuyerId") REFERENCES "shop_customer" ("Id") ON DELETE CASCADE
);


CREATE TABLE "Profile" (
    "ProfileId" INTEGER NOT NULL CONSTRAINT "PK_Profile" PRIMARY KEY AUTOINCREMENT,
    "CustomerId" INTEGER NOT NULL,
    "Ratio" REAL NOT NULL,
    "Score" REAL NOT NULL,
    "Small" INTEGER NOT NULL,
    "Tiny" INTEGER NOT NULL,
    "Born" TEXT NOT NULL,
    "Wake" TEXT NOT NULL,
    "Length" TEXT NOT NULL,
    "Seen" TEXT NOT NULL,
    "Picture" BLOB NULL,
    CONSTRAINT "FK_Profile_shop_customer_CustomerId" FOREIGN KEY ("CustomerId") REFERENCES "shop_customer" ("Id") ON DELETE CASCADE
);


CREATE TABLE "Seats" (
    "Row" INTEGER NOT NULL,
    "Letter" TEXT NOT NULL,
    "HolderId" INTEGER NULL,
    CONSTRAINT "PK_Seats" PRIMARY KEY ("Row", "Letter"),
    CONSTRAINT "FK_Seats_shop_customer_HolderId" FOREIGN KEY ("HolderId") REFERENCES "shop_customer" ("Id") ON DELETE SET NULL
);


CREATE TABLE "Line" (
    "Id" INTEGER NOT NULL CONSTRAINT "PK_Line" PRIMARY KEY AUTOINCREMENT,
    "Sku" TEXT NOT NULL,
    "Units" INTEGER NOT NULL,
    "Sent" INTEGER NOT NULL,
    "OrderKey" TEXT NULL,
    CONSTRAINT "FK_Line_Orders_OrderKey" FOREIGN KEY ("OrderKey") REFERENCES "Orders" ("Key")
);


CREATE INDEX "IX_Line_OrderKey" ON "Line" ("OrderKey");


CREATE INDEX "IX_Nodes_ParentId" ON "Nodes" ("ParentId");


CREATE INDEX "IX_Orders_BuyerId" ON "Orders" ("BuyerId");


CREATE UNIQUE INDEX "IX_Profile_CustomerId" ON "Profile" ("CustomerId");


CREATE INDEX "IX_Seats_HolderId" ON "Seats" ("HolderId");


CREATE UNIQUE INDEX "IX_shop_customer_Code" ON "shop_customer" ("Code");


