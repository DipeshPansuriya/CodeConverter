namespace Shop;

// Stands in for app/OtherSession.cs: a real second session.
public static class OtherSession
{
    public static Func<string, Task> Real = _ => Task.CompletedTask;
    public static Task Execute(string sql) => Real(sql);
}
