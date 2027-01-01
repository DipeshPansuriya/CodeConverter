using FastEndpoints;
using Judge;

var builder = WebApplication.CreateBuilder(args);
builder.Services.AddFastEndpoints();
builder.Services.AddSingleton<IShelf, Shelf>();
var app = builder.Build();
app.UseFastEndpoints();
app.Run();
