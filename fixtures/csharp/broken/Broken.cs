// Deliberately broken: missing parenthesis, missing semicolon, unclosed class.
namespace Broken;

public class BrokenService
{
    public int Add(int a, int b
    {
        return a + b
    }

    public string Name() => "broken";
