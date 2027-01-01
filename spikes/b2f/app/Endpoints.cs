using FastEndpoints;
using FluentValidation;
using Microsoft.AspNetCore.Http.HttpResults;

namespace Judge;

public class BookList
{
    public List<Book> Books { get; set; } = new List<Book>();
    public int PageCount { get; set; }
}

public class ListBooks(IShelf shelf) : EndpointWithoutRequest<BookList>
{
    public override void Configure()
    {
        Get("api/books");
        AllowAnonymous();
        Description(d => d.Produces<BookList>().WithTags("Books"));
    }

    public override async Task<BookList> ExecuteAsync(CancellationToken ct)
    {
        var response = new BookList { Books = shelf.All(), PageCount = 0 };
        return response;
    }
}

public class CountedBooks(IShelf shelf) : EndpointWithoutRequest<BookList>
{
    public override void Configure()
    {
        Get("api/counted");
        AllowAnonymous();
    }

    public override async Task<BookList> ExecuteAsync(CancellationToken ct)
    {
        return new BookList { Books = shelf.All(), PageCount = 7 };
    }
}

public class BookById
{
    public int BookId { get; init; }

    public BookById(int bookId)
    {
        BookId = bookId;
    }
}

public class GetBook(IShelf shelf) : Endpoint<BookById, Results<Ok<Book>, NotFound>>
{
    public override void Configure()
    {
        Get("api/books/{bookId}");
        AllowAnonymous();
    }

    public override async Task<Results<Ok<Book>, NotFound>> ExecuteAsync(BookById request, CancellationToken ct)
    {
        var book = shelf.Find(request.BookId);
        if (book is null)
            return TypedResults.NotFound();
        return TypedResults.Ok(new Book { Id = book.Id, Name = book.Name, Note = book.Note, Price = book.Price });
    }
}

public class LockedBooks(IShelf shelf) : EndpointWithoutRequest<BookList>
{
    public override void Configure()
    {
        Get("api/locked");
    }

    public override async Task<BookList> ExecuteAsync(CancellationToken ct)
    {
        return new BookList();
    }
}

public class AdminBooks : EndpointWithoutRequest<BookList>
{
    public override void Configure()
    {
        Get("api/admin");
        Roles("Admin");
    }

    public override async Task<BookList> ExecuteAsync(CancellationToken ct)
    {
        return new BookList();
    }
}

public class OtherOptions : EndpointWithoutRequest<BookList>
{
    public override void Configure()
    {
        Get("api/versioned");
        AllowAnonymous();
        Version(1);
    }

    public override async Task<BookList> ExecuteAsync(CancellationToken ct)
    {
        return new BookList();
    }
}

public class CheckedById
{
    public int BookId { get; init; }

    public CheckedById(int bookId)
    {
        BookId = bookId;
    }
}

public class CheckedByIdValidator : Validator<CheckedById>
{
    public CheckedByIdValidator()
    {
        RuleFor(x => x.BookId).InclusiveBetween(1, 100);
    }
}

public class GetChecked : Endpoint<CheckedById, Book>
{
    public override void Configure()
    {
        Get("api/checked/{bookId}");
        AllowAnonymous();
    }

    public override async Task<Book> ExecuteAsync(CheckedById request, CancellationToken ct)
    {
        return new Book { Id = request.BookId, Name = "checked", Note = null, Price = 1m };
    }
}
