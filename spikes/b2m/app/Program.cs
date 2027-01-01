using Judge;
using Microsoft.AspNetCore.Mvc;

var builder = WebApplication.CreateBuilder(args);
var app = builder.Build();

var things = app.MapGroup("/things");
things.MapGet("/text", Handlers.Text);
things.MapGet("/one/{id}", Handlers.One);
things.MapGet("/maybe/{id}", Handlers.Maybe);
things.MapGet("/number/{id:int}", Handlers.Number);
things.MapGet("/query", Handlers.Query);
things.MapGet("/optional", Handlers.Optional);
things.MapGet("/flags", Handlers.Flags);
things.MapGet("/ok/{id}", Handlers.Typed);
things.MapGet("/either/{id}", Handlers.Either);
things.MapGet("/status/{id}", Handlers.Status);
things.MapGet("/words", Handlers.Words);
things.MapGet("/none", Handlers.Nothing);
things.MapDelete("/{id}", Handlers.Remove);
things.MapPost("/", Handlers.Add);
var deeper = things.MapGroup("/deeper");
deeper.MapPut("/{id}", Handlers.Change);
deeper.MapPatch("/{id}", Handlers.Rename);

// Shapes that are refused.
things.MapGet("/lambda", () => "lambda");
things.MapGet("/context", Handlers.Context);
things.MapGet("/header", Handlers.Header);
things.MapGet("/group", Handlers.Grouped);

app.Run();
