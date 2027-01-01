using Microsoft.EntityFrameworkCore;
using Microsoft.EntityFrameworkCore.Diagnostics;
using Shop;

var builder = WebApplication.CreateBuilder(args);
builder.Services.AddControllers();
builder.Services.AddScoped<ISaveChangesInterceptor, AuditInterceptor>();
builder.Services.AddScoped<ISaveChangesInterceptor, DispatchEventsInterceptor>();
builder.Services.AddDbContext<ShopContext>(o => o.UseSqlite(builder.Configuration.GetConnectionString("Shop")));
builder.Services.AddDbContext<ConduitContext>(o => o.UseSqlite(builder.Configuration.GetConnectionString("Shop")));
builder.Services.AddDbContext<CatalogContext>(o => o.UseSqlite(builder.Configuration.GetConnectionString("Shop")));
builder.Services.AddDbContext<OrderContext>(o => o.UseSqlite(builder.Configuration.GetConnectionString("Shop")));
builder.Services.AddDbContext<TodoContext>((sp, o) =>
{
    o.AddInterceptors(sp.GetServices<ISaveChangesInterceptor>());
    o.UseSqlite(builder.Configuration.GetConnectionString("Shop"));
});
var app = builder.Build();
app.MapControllers();
app.Run();
