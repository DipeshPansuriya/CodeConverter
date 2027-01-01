namespace Hierarchy;

public static class Cases
{
    public static string BaseArgument()
    {
        var id = Guid.Parse("11111111-2222-3333-4444-555555555555");
        var a = new Answer(id);
        return $"{a.CorrelationId()} {a.Source} {a.Count}";
    }

    public static string BaseParameterless()
    {
        var a = new Answer();
        var b = new Answer();
        return $"{a.Source} {a.Count} {(a.CorrelationId() == Guid.Empty ? "empty" : "made")} {(a.CorrelationId() == b.CorrelationId() ? "shared" : "own")} {(a.CorrelationId() == a.CorrelationId() ? "kept" : "lost")}";
    }

    public static string InheritedDefaults()
    {
        var box = new Crate();
        return $"{box.Name} {box.Size} {(box.Open ? "yes" : "no")} {box.Visits} {box.Depth}";
    }

    public static string InheritedMethods()
    {
        var box = new Crate("crate");
        box.Visit(2);
        box.Visit(box.Depth);
        return box.Show();
    }

    public static string InheritedChange()
    {
        var box = new Crate();
        box.Visit(4);
        box.Visit(5);
        return $"{box.Visits} {box.Label} {box.Describe("again")}";
    }

    public static string ThreeLevels()
    {
        var leaf = new Leaf(3);
        return leaf.Show();
    }

    public static string Overridden()
    {
        var square = new Square();
        return $"{square.Sides()} {square.Kind}";
    }

    public static string VirtualKept()
    {
        var sale = new Sale();
        return $"{sale.Twice()} {sale.Four()} {sale.Net()}";
    }

    public static string Words()
    {
        var note = new Note();
        return note.ToString();
    }
}
