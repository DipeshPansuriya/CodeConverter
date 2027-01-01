namespace Shop;

// A second database session acting between two steps of one request.
// The judge and the run script put a real one here; this body does nothing.
public static class OtherSession
{
    public static Task Execute(string sql) => Task.CompletedTask;
}
