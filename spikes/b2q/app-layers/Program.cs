using Microsoft.EntityFrameworkCore;
using Store;

var builder = WebApplication.CreateBuilder(args);
builder.Services.AddControllers();
builder.Services.AddDbContext<StoreContext>(o => o.UseSqlite(builder.Configuration.GetConnectionString("Shop")));
builder.Services.AddScoped<IStoreContext>(provider => provider.GetRequiredService<StoreContext>());
builder.Services.AddStore();
builder.Services.AddTransient<ICatalogService, CatalogService>();
var app = builder.Build();
app.MapControllers();
app.Run();
