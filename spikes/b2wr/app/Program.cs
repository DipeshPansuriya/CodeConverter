using Microsoft.EntityFrameworkCore;
using Shop;

var builder = WebApplication.CreateBuilder(args);
builder.Services.AddControllers();
builder.Services.AddDbContext<ConduitContext>(o => o.UseSqlite(builder.Configuration.GetConnectionString("Shop")));
var app = builder.Build();
app.MapControllers();
app.Run();
