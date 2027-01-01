using Microsoft.EntityFrameworkCore;

// Synthetic model. Table names are chosen so that ordinal name order, add order and
// dependency order all differ.

// Three unrelated types: class order, table order (ordinal: Apple, Cherry, banana) differ.
public class Alpha { public int Id { get; set; } public string Name { get; set; } }   // table "banana"
public class Beta { public int Id { get; set; } public string Name { get; set; } }    // table "Cherry"
public class Gamma { public int Id { get; set; } public string Name { get; set; } }   // table "Apple"

public class Author { public int Id { get; set; } public string Name { get; set; } public List<Book> Books { get; set; } = []; }
public class Book { public int Id { get; set; } public int AuthorId { get; set; } public Author Author { get; set; } public string Title { get; set; } }

public class Manual { public int Id { get; set; } public string Name { get; set; } }              // key set by the app
public class Token { public Guid Id { get; set; } public string Name { get; set; } }              // GUID key
public class Code { public string Id { get; set; } public string Name { get; set; } }             // string key
public class Seat { public string Hall { get; set; } public int Num { get; set; } public string Name { get; set; } } // composite key

public class Node { public int Id { get; set; } public string Name { get; set; } public int? ParentId { get; set; } public Node Parent { get; set; } public List<Node> Children { get; set; } = []; }

// Two tables that refer to each other.
public class Team { public int Id { get; set; } public string Name { get; set; } public int? CaptainId { get; set; } public Player Captain { get; set; } public List<Player> Players { get; set; } = []; }
public class Player { public int Id { get; set; } public string Name { get; set; } public int TeamId { get; set; } public Team Team { get; set; } }

public class Slot { public int Id { get; set; } public int Position { get; set; } public string Name { get; set; } }   // unique Position

// Cascade shapes under one principal.
public class Folder
{
    public int Id { get; set; } public string Name { get; set; }
    public List<Doc> Docs { get; set; } = [];      // required, Cascade
    public List<Memo> Memos { get; set; } = [];    // optional, ClientSetNull (EF default)
    public List<Note> Notes { get; set; } = [];    // optional, SetNull
    public List<Clip> Clips { get; set; } = [];    // optional, Cascade
    public List<Pin> Pins { get; set; } = [];      // required, Restrict
    public List<Stub> Stubs { get; set; } = [];    // required, ClientCascade
}
public class Doc { public int Id { get; set; } public int FolderId { get; set; } public Folder Folder { get; set; } public string Name { get; set; } public List<Page> Pages { get; set; } = []; }
public class Page { public int Id { get; set; } public int DocId { get; set; } public Doc Doc { get; set; } public string Name { get; set; } }
public class Memo { public int Id { get; set; } public int? FolderId { get; set; } public Folder Folder { get; set; } public string Name { get; set; } }
public class Note { public int Id { get; set; } public int? FolderId { get; set; } public Folder Folder { get; set; } public string Name { get; set; } }
public class Clip { public int Id { get; set; } public int? FolderId { get; set; } public Folder Folder { get; set; } public string Name { get; set; } }
public class Pin { public int Id { get; set; } public int FolderId { get; set; } public Folder Folder { get; set; } public string Name { get; set; } }
public class Stub { public int Id { get; set; } public int FolderId { get; set; } public Folder Folder { get; set; } public string Name { get; set; } }

// Join rows.
public class User { public int Id { get; set; } public string Name { get; set; } public List<Follow> Following { get; set; } = []; public List<Favourite> Favourites { get; set; } = []; }
public class Article { public int Id { get; set; } public string Title { get; set; } public List<Favourite> Favourites { get; set; } = []; public List<Label> Labels { get; set; } = []; }
public class Favourite { public int UserId { get; set; } public User User { get; set; } public int ArticleId { get; set; } public Article Article { get; set; } }
public class Follow { public int FollowerId { get; set; } public User Follower { get; set; } public int FollowedId { get; set; } public User Followed { get; set; } }
public class Label { public string Id { get; set; } public List<Article> Articles { get; set; } = []; }     // many-to-many with Article, no join class

public class Item { public int Id { get; set; } public string Name { get; set; } public int Stock { get; set; } public int Version { get; set; } } // Version is a concurrency token
public class Plain { public int Id { get; set; } public string Name { get; set; } public int Stock { get; set; } }

public class Db(DbContextOptions<Db> options) : DbContext(options)
{
    protected override void OnModelCreating(ModelBuilder m)
    {
        m.Entity<Alpha>().ToTable("banana");
        m.Entity<Beta>().ToTable("Cherry");
        m.Entity<Gamma>().ToTable("Apple");
        m.Entity<Author>().ToTable("Author");
        m.Entity<Book>().ToTable("Book");
        m.Entity<Manual>().ToTable("Manual").Property(x => x.Id).ValueGeneratedNever();
        m.Entity<Token>().ToTable("Token");
        m.Entity<Code>().ToTable("Code");
        m.Entity<Seat>().ToTable("Seat").HasKey(x => new { x.Hall, x.Num });
        m.Entity<Node>().ToTable("Node").HasOne(x => x.Parent).WithMany(x => x.Children).HasForeignKey(x => x.ParentId);
        m.Entity<Team>().ToTable("Team").HasOne(x => x.Captain).WithMany().HasForeignKey(x => x.CaptainId);
        m.Entity<Player>().ToTable("Player").HasOne(x => x.Team).WithMany(x => x.Players).HasForeignKey(x => x.TeamId);
        m.Entity<Slot>().ToTable("Slot").HasIndex(x => x.Position).IsUnique();
        m.Entity<Folder>().ToTable("Folder");
        m.Entity<Doc>().ToTable("Doc").HasOne(x => x.Folder).WithMany(x => x.Docs).OnDelete(DeleteBehavior.Cascade);
        m.Entity<Page>().ToTable("Page").HasOne(x => x.Doc).WithMany(x => x.Pages).OnDelete(DeleteBehavior.Cascade);
        m.Entity<Memo>().ToTable("Memo").HasOne(x => x.Folder).WithMany(x => x.Memos);
        m.Entity<Note>().ToTable("Note").HasOne(x => x.Folder).WithMany(x => x.Notes).OnDelete(DeleteBehavior.SetNull);
        m.Entity<Clip>().ToTable("Clip").HasOne(x => x.Folder).WithMany(x => x.Clips).OnDelete(DeleteBehavior.Cascade);
        m.Entity<Pin>().ToTable("Pin").HasOne(x => x.Folder).WithMany(x => x.Pins).OnDelete(DeleteBehavior.Restrict);
        m.Entity<Stub>().ToTable("Stub").HasOne(x => x.Folder).WithMany(x => x.Stubs).OnDelete(DeleteBehavior.ClientCascade);
        m.Entity<User>().ToTable("User");
        m.Entity<Article>().ToTable("Article").HasMany(x => x.Labels).WithMany(x => x.Articles);
        m.Entity<Label>().ToTable("Label");
        m.Entity<Favourite>().ToTable("Favourite").HasKey(x => new { x.UserId, x.ArticleId });
        m.Entity<Follow>().ToTable("Follow").HasKey(x => new { x.FollowerId, x.FollowedId });
        m.Entity<Follow>().HasOne(x => x.Follower).WithMany(x => x.Following).HasForeignKey(x => x.FollowerId);
        m.Entity<Follow>().HasOne(x => x.Followed).WithMany().HasForeignKey(x => x.FollowedId);
        m.Entity<Item>().ToTable("Item").Property(x => x.Version).IsConcurrencyToken();
        m.Entity<Plain>().ToTable("Plain");
    }
}
