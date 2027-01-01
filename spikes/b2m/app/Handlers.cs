using Microsoft.AspNetCore.Http.HttpResults;
using Microsoft.AspNetCore.Mvc;

namespace Judge;

public class Item
{
    public int Id { get; set; }
    public string Name { get; set; } = "";
}

public record Filter(int Page);

public static class Handlers
{
    public static string Text() => "plain";

    public static Item One(int id) => new Item { Id = id, Name = "one" };

    public static Item? Maybe(int id)
    {
        if (id == 0) return null;
        return new Item { Id = id, Name = "maybe" };
    }

    public static string Number(int id) => $"number {id}";

    public static string Query(string name, int page) => $"{name}/{page}";

    public static string Optional(string? name, int? page, int size = 10)
    {
        if (name == null) return $"no name {size}";
        if (page == null) return $"{name} no page {size}";
        return $"{name} {page} {size}";
    }

    public static string Flags(bool on, Guid key) => $"{on} {key}";

    public static Ok<Item> Typed(int id) => TypedResults.Ok(new Item { Id = id, Name = "typed" });

    public static Results<Ok<Item>, NotFound> Either(int id)
    {
        if (id == 0) return TypedResults.NotFound();
        return TypedResults.Ok(new Item { Id = id, Name = "either" });
    }

    public static IResult Status(int id)
    {
        if (id == 1) return Results.Ok("a string");
        if (id == 2) return TypedResults.BadRequest();
        if (id == 3) return TypedResults.BadRequest("why");
        if (id == 4) return TypedResults.Unauthorized();
        if (id == 5) return TypedResults.Conflict(new Item { Id = id, Name = "taken" });
        if (id == 6) return TypedResults.UnprocessableEntity(id);
        if (id == 7) return Results.NotFound("gone");
        return TypedResults.Ok();
    }

    public static async Task<Ok<string>> Words(CancellationToken cancellationToken)
    {
        await Task.Delay(1, cancellationToken);
        return TypedResults.Ok("é <b> \"q\"");
    }

    public static void Nothing() { }

    public static NoContent Remove(int id) => TypedResults.NoContent();

    public static Created<int> Add(Item item) => TypedResults.Created($"/things/{item.Id}", item.Id);

    public static Results<Ok<Item>, BadRequest> Change(int id, Item item)
    {
        if (id != item.Id) return TypedResults.BadRequest();
        return TypedResults.Ok(item);
    }

    public static Created<Item> Rename(int id, Item item) => TypedResults.Created($"/things/{id}", item);

    public static string Context(HttpContext context) => context.Request.Method;

    public static string Header([FromHeader] string agent) => agent;

    public static string Grouped([AsParameters] Filter filter) => $"{filter.Page}";
}
