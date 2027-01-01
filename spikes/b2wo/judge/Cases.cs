public static partial class Cases
{
    public static IEnumerable<Case> All() => Cascade().Concat(Inserts()).Concat(Changes()).Concat(Joins()).Concat(Fixup()).Concat(Saves()).Concat(Concurrency());
}
