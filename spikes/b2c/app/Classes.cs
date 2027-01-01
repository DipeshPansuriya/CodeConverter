namespace Hierarchy;

public abstract class BaseMessage
{
    protected Guid _correlationId = Guid.NewGuid();
    public Guid CorrelationId() => _correlationId;
}

public abstract class BaseResponse : BaseMessage
{
    protected BaseResponse(Guid correlationId) { _correlationId = correlationId; }
    protected BaseResponse() { }
    public string Source { get; set; } = "api";
}

public class Answer : BaseResponse
{
    public Answer(Guid correlationId) : base(correlationId) { }
    public Answer() { Count = 2; }
    public int Count { get; set; }
}

public abstract class Named
{
    public string Name { get; set; } = "none";
    public int Size = 7;
    public bool Open { get; protected set; }
    public int Visits;
    public void Visit(int by) { Visits = Visits + by; }
    public string Label => $"{Name}:{Size}";
    public string Describe(string tail)
    {
        return $"{Name}/{Size} {tail}";
    }
}

public class Crate : Named
{
    public int Depth = 3;
    public Crate() { }
    public Crate(string name) { Name = name; Open = true; }
    public string Show()
    {
        var said = Describe("box");
        var open = Open ? "yes" : "no";
        return $"{said} {Visits} {open}";
    }
}

public class Base
{
    public int Level;
    public int Kept;
    public Base(int level) { Level = level; Kept = level; }
}

public class Middle : Base
{
    public int Wide;
    public Middle(int level, int wide) : base(level) { Wide = wide; }
}

public class Leaf : Middle
{
    public Leaf(int level) : base(level, 40) { Level = 100; }
    public string Show() => $"{Level} {Kept} {Wide}";
}

public abstract class Shape
{
    public virtual int Sides() => 0;
    public virtual string Kind => "shape";
}

public class Square : Shape
{
    public Square() { }
    public override int Sides() => 4;
    public override string Kind => "square";
}

public class Price
{
    public int Amount = 5;
    public virtual int Twice() => Amount * 2;
    public int Four() => Twice() * 2;
}

public class Sale : Price
{
    public int Off = 1;
    public Sale() { }
    public int Net() => Four() - Off;
}

public class Note
{
    public Note() { }
    public override string ToString() => "note";
}
