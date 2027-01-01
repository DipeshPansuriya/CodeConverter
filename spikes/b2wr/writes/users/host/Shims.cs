// What RealWorld takes from packages that are not in the offline feed: the parts of
// Mediator it names, Mapperly's attributes and the two methods its generator writes, and
// the SQL Server exception ConduitContext names. Nothing of the handlers is replaced.
using FluentValidation;

namespace Mediator
{
    public interface IMessage { }
    public interface IRequest<out TResponse> : IMessage { }
    public interface IRequestHandler<in TRequest, TResponse> where TRequest : IRequest<TResponse>
    {
        ValueTask<TResponse> Handle(TRequest request, CancellationToken cancellationToken);
    }
    public delegate ValueTask<TResponse> MessageHandlerDelegate<in TRequest, TResponse>(TRequest request, CancellationToken cancellationToken);
    public interface IPipelineBehavior<TRequest, TResponse> where TRequest : notnull, IMessage
    {
        ValueTask<TResponse> Handle(TRequest request, MessageHandlerDelegate<TRequest, TResponse> next, CancellationToken cancellationToken);
    }
    public interface IMediator
    {
        ValueTask<TResponse> Send<TResponse>(IRequest<TResponse> request, CancellationToken cancellationToken);
    }
    // The order of AddConduit: validation, then the transaction, then the handler.
    public sealed class Sender(IServiceProvider services) : IMediator
    {
        public ValueTask<TResponse> Send<TResponse>(IRequest<TResponse> request, CancellationToken cancellationToken) =>
            (ValueTask<TResponse>)typeof(Sender).GetMethod(nameof(Run), System.Reflection.BindingFlags.NonPublic | System.Reflection.BindingFlags.Instance)!
                .MakeGenericMethod(request.GetType(), typeof(TResponse))
                .Invoke(this, System.Reflection.BindingFlags.DoNotWrapExceptions, null, [request, cancellationToken], null)!;

        ValueTask<TResponse> Run<TRequest, TResponse>(TRequest request, CancellationToken cancellationToken) where TRequest : IRequest<TResponse>
        {
            MessageHandlerDelegate<TRequest, TResponse> handle = services.GetRequiredService<IRequestHandler<TRequest, TResponse>>().Handle;
            var transaction = new Conduit.Infrastructure.DBContextTransactionPipelineBehavior<TRequest, TResponse>(
                services.GetRequiredService<Conduit.Infrastructure.ConduitContext>());
            MessageHandlerDelegate<TRequest, TResponse> inside = (r, c) => transaction.Handle(r, handle, c);
            var validation = new Conduit.Infrastructure.ValidationPipelineBehavior<TRequest, TResponse>(
                services.GetServices<IValidator<TRequest>>());
            return validation.Handle(request, inside, cancellationToken);
        }
    }
}

namespace Riok.Mapperly.Abstractions
{
    public sealed class MapperAttribute : Attribute { }
    [AttributeUsage(AttributeTargets.Method, AllowMultiple = true)]
    public sealed class MapperIgnoreSourceAttribute(string name) : Attribute { public string Name => name; }
    [AttributeUsage(AttributeTargets.Method, AllowMultiple = true)]
    public sealed class MapperIgnoreTargetAttribute(string name) : Attribute { public string Name => name; }
}

namespace Conduit.Features
{
    public partial class ConduitMapper
    {
        public partial Users.User PersonToUser(Conduit.Domain.Person person) =>
            new() { Username = person.Username, Email = person.Email, Bio = person.Bio, Image = person.Image };
        public partial Profiles.Profile PersonToProfile(Conduit.Domain.Person person) => throw new NotSupportedException();
    }
}
