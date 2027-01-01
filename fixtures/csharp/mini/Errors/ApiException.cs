using System.Net;

namespace MiniShop.Errors;

public class ApiException : Exception
{
    public int StatusCode { get; }

    public ApiException(int statusCode, string message) : base(message)
    {
        StatusCode = statusCode;
    }

    public ApiException(HttpStatusCode statusCode, string message) : this((int)statusCode, message)
    {
    }
}

public class NotFoundException : ApiException
{
    public NotFoundException(string entity, Guid id)
        : base(HttpStatusCode.NotFound, $"{entity} {id} was not found")
    {
    }
}

public class ConflictException : ApiException
{
    public ConflictException(string message) : base(HttpStatusCode.Conflict, message)
    {
    }
}
