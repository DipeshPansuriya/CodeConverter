// Row 3004: what a judge needs to seed a SQL Server database. Seeds give keys by
// hand, which SQL Server refuses on an identity column.
using Microsoft.EntityFrameworkCore;
using Microsoft.EntityFrameworkCore.Infrastructure;
using Microsoft.EntityFrameworkCore.Metadata;

public sealed class Explicit(ModelCustomizerDependencies dependencies) : RelationalModelCustomizer(dependencies)
{
    public static string[] Entities = [];

    public override void Customize(ModelBuilder modelBuilder, DbContext context)
    {
        base.Customize(modelBuilder, context);
        foreach (var type in modelBuilder.Model.GetEntityTypes().Where(t => Entities.Contains(t.ClrType.Name)))
            type.FindPrimaryKey()!.Properties[0].ValueGenerated = ValueGenerated.Never;
    }

    /// The address is taken from the environment: it holds a password.
    public static string Address(string given) =>
        given == "env" ? Environment.GetEnvironmentVariable("B2_ADDRESS")! : given;
}
