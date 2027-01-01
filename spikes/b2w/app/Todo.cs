using Microsoft.EntityFrameworkCore;
using Microsoft.EntityFrameworkCore.Diagnostics;

namespace Shop;

// CleanArchitecture's shape: audit and domain events through save interceptors.
public abstract class Auditable
{
    public DateTime Created { get; set; }
    public string? CreatedBy { get; set; }
    public DateTime LastModified { get; set; }
    public string? LastModifiedBy { get; set; }
}

public class TodoItem : Auditable
{
    public int Id { get; set; }
    public string Title { get; set; } = "";
    public bool Done { get; set; }
    public List<string> Pending { get; } = new();
}

public class EventLog
{
    public int Id { get; set; }
    public string Name { get; set; } = "";
}

public class TodoContext(DbContextOptions<TodoContext> options) : DbContext(options)
{
    public DbSet<TodoItem> TodoItems { get; set; } = null!;
    public DbSet<EventLog> EventLogs { get; set; } = null!;

    protected override void OnModelCreating(ModelBuilder modelBuilder)
    {
        modelBuilder.Entity<TodoItem>().Ignore(x => x.Pending);
    }
}

public class AuditInterceptor : SaveChangesInterceptor
{
    public override ValueTask<InterceptionResult<int>> SavingChangesAsync(DbContextEventData eventData, InterceptionResult<int> result, CancellationToken cancellationToken = default)
    {
        foreach (var entry in eventData.Context!.ChangeTracker.Entries<Auditable>())
        {
            if (entry.State is EntityState.Added or EntityState.Modified)
            {
                var now = DateTime.UtcNow;
                if (entry.State == EntityState.Added)
                {
                    entry.Entity.CreatedBy = "tester";
                    entry.Entity.Created = now;
                }
                entry.Entity.LastModifiedBy = "tester";
                entry.Entity.LastModified = now;
            }
        }
        return base.SavingChangesAsync(eventData, result, cancellationToken);
    }
}

// Events are handled before the save: a handler's rows go in the same save.
public class DispatchEventsInterceptor : SaveChangesInterceptor
{
    public override ValueTask<InterceptionResult<int>> SavingChangesAsync(DbContextEventData eventData, InterceptionResult<int> result, CancellationToken cancellationToken = default)
    {
        var context = eventData.Context!;
        var entities = context.ChangeTracker.Entries<TodoItem>().Where(e => e.Entity.Pending.Any()).Select(e => e.Entity).ToList();
        foreach (var entity in entities)
        {
            foreach (var name in entity.Pending)
            {
                if (name == "boom")
                {
                    throw new InvalidOperationException("handler failed");
                }
                context.Add(new EventLog { Name = name });
            }
            entity.Pending.Clear();
        }
        return base.SavingChangesAsync(eventData, result, cancellationToken);
    }
}

public class Order
{
    public int Id { get; set; }
    public string Buyer { get; set; } = "";
}

public class Outbox
{
    public int Id { get; set; }
    public string Text { get; set; } = "";
}

// Events handled after the save: the handler sees the new id and saves again.
public class OrderContext(DbContextOptions<OrderContext> options) : DbContext(options)
{
    public DbSet<Order> Orders { get; set; } = null!;
    public DbSet<Outbox> Outbox { get; set; } = null!;

    public override async Task<int> SaveChangesAsync(CancellationToken cancellationToken = default)
    {
        var added = ChangeTracker.Entries<Order>().Where(e => e.State == EntityState.Added).Select(e => e.Entity).ToList();
        var count = await base.SaveChangesAsync(cancellationToken);
        foreach (var order in added)
        {
            if (order.Buyer == "boom")
            {
                throw new InvalidOperationException("handler failed");
            }
            Outbox.Add(new Outbox { Text = $"order {order.Id}" });
        }
        if (added.Count > 0)
        {
            await base.SaveChangesAsync(cancellationToken);
        }
        return count;
    }
}
