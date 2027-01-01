using MiniShop.Features.Orders;
using MiniShop.Services;

var builder = WebApplication.CreateBuilder(args);

builder.Services.AddControllers();
// DI registration: expected to end as a stub (Manual work) in the POC.
builder.Services.AddSingleton<IOrderService, OrderService>();
builder.Services.AddSingleton<Create.Handler>();

var app = builder.Build();

app.MapControllers();
app.Run();
