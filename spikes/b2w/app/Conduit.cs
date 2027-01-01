using Microsoft.Data.Sqlite;
using Microsoft.EntityFrameworkCore;
using Npgsql;

namespace Shop;

public class Person
{
    public int Id { get; set; }
    public string Username { get; set; } = "";
    public string Email { get; set; } = "";
    public string Phone { get; set; } = "";
}

public class AppError(string field, string message) : Exception(message)
{
    public string Field { get; } = field;
}

// The shape of RealWorld's context: known unique indexes become the app's own error.
public class ConduitContext(DbContextOptions<ConduitContext> options) : DbContext(options)
{
    private static readonly string[] UniqueFields = ["Username", "Email"];

    public DbSet<Person> Persons { get; set; } = null!;

    protected override void OnModelCreating(ModelBuilder modelBuilder)
    {
        modelBuilder.Entity<Person>(b =>
        {
            b.HasIndex(x => x.Username).IsUnique();
            b.HasIndex(x => x.Email).IsUnique();
            b.HasIndex(x => x.Phone).IsUnique();
        });
    }

    public override async Task<int> SaveChangesAsync(CancellationToken cancellationToken = default)
    {
        try
        {
            return await base.SaveChangesAsync(cancellationToken);
        }
        catch (DbUpdateException exception)
            when (exception.InnerException
                    is SqliteException { SqliteExtendedErrorCode: 2067 or 1555 }
                        or PostgresException { SqlState: "23505" }
            )
        {
            var detail = exception.InnerException.Message;
            var field = UniqueFields.FirstOrDefault(name =>
                detail.Contains($"Persons.{name}", StringComparison.Ordinal)
                || detail.Contains($"IX_Persons_{name}", StringComparison.Ordinal)
            );
            if (field == null)
            {
                throw;
            }
            throw new AppError(field.ToLowerInvariant(), "has already been taken");
        }
    }
}
