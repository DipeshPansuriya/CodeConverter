using System.ComponentModel.DataAnnotations;
using System.ComponentModel.DataAnnotations.Schema;
using Microsoft.EntityFrameworkCore;
using Microsoft.EntityFrameworkCore.Metadata.Builders;

namespace Planted;

public abstract class Base
{
    public int Id { get; protected set; }
}

public enum Grade { Low = 0, High = 1 }

[Index(nameof(Code), IsUnique = true)]
[Table("shop_customer")]
public class Customer : Base
{
    public string Code { get; set; } = "";
    [Column("full_name"), MaxLength(120)]
    public string Name { get; set; } = "";
    [Unicode(false), MaxLength(20)]
    public string? Phone { get; set; }
    [Required]
    public string? Email { get; set; }
    public Grade Grade { get; set; }
    public Grade? Second { get; set; }
    public Grade Text { get; set; }
    [NotMapped]
    public int Cache { get; set; }
    public int Total => 1;
    public string Label { get; } = "";
    public Address Home { get; set; } = new();
    public Address? Work { get; set; }
    public Profile? Profile { get; set; }
    public List<Order> Orders { get; set; } = new();
}

public class Address
{
    public string Street { get; set; } = "";
    public string? Zip { get; set; }
    public int Floor { get; set; }
}

public class Profile
{
    public long ProfileId { get; set; }
    public int CustomerId { get; set; }
    public Customer Customer { get; set; } = null!;
    public float Ratio { get; set; }
    public double Score { get; set; }
    public short Small { get; set; }
    public byte Tiny { get; set; }
    public DateOnly Born { get; set; }
    public TimeOnly Wake { get; set; }
    public TimeSpan Length { get; set; }
    public DateTimeOffset Seen { get; set; }
    public byte[]? Picture { get; set; }
}

public class Order
{
    [Key]
    public Guid Key { get; set; }
    public Customer Buyer { get; set; } = null!;
    public decimal Sum { get; set; }
    public decimal Tax { get; set; }
    public DateTime At { get; set; }
    private readonly List<Line> _lines = new();
    public IReadOnlyCollection<Line> Lines => _lines.AsReadOnly();
}

public class Line : Base
{
    public string Sku { get; private set; } = "";
    public int Units { get; private set; }
    public bool Sent { get; private set; }
}

public class Node
{
    public long Id { get; set; }
    public long? ParentId { get; set; }
    public Node? Parent { get; set; }
    public List<Node> Children { get; set; } = new();
    public string Slug { get; set; } = "";
}

public class Seat
{
    public int Row { get; set; }
    public string Letter { get; set; } = "";
    public int? HolderId { get; set; }
    public Customer? Holder { get; set; }
}

public class SeatConfiguration : IEntityTypeConfiguration<Seat>
{
    public void Configure(EntityTypeBuilder<Seat> builder)
    {
        builder.ToTable("Seats", "hall");
        builder.HasKey(s => new { s.Row, s.Letter });
        builder.Property(s => s.Letter).HasMaxLength(2);
        builder.HasOne(s => s.Holder).WithMany().HasForeignKey(s => s.HolderId).OnDelete(DeleteBehavior.SetNull);
    }
}

public class Shop(DbContextOptions<Shop> options) : DbContext(options)
{
    public DbSet<Customer> Customers => Set<Customer>();
    public DbSet<Order> Orders => Set<Order>();
    public DbSet<Node> Nodes => Set<Node>();
    public DbSet<Seat> Seats => Set<Seat>();

    protected override void OnModelCreating(ModelBuilder builder)
    {
        builder.ApplyConfigurationsFromAssembly(typeof(Shop).Assembly);
        builder.Entity<Customer>(b =>
        {
            b.Property(x => x.Text).HasConversion<string>();
            b.OwnsOne(x => x.Home, a => a.Property(p => p.Street).HasMaxLength(80));
            b.OwnsOne(x => x.Work);
        });
        builder.Entity<Order>(b =>
        {
            b.Property(x => x.Sum).HasPrecision(10, 3);
            b.Property(x => x.Tax).HasColumnType("decimal(9,4)");
        });
        builder.Entity<Line>().Property(x => x.Sku).HasMaxLength(40);
        builder.Entity<Node>().HasAlternateKey(x => x.Slug);
    }
}
