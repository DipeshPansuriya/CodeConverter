#!/usr/bin/env python3
"""Puts one start point before the follow insert on both sides, in temporary copies only:
two requests have both read "not followed" before either writes.
usage: gate.py <EF judge folder> <converted out folder> <main.rs file>"""
import pathlib, sys

judge, out, main = map(pathlib.Path, sys.argv[1:4])


def swap(path, old, new):
    text = path.read_text()
    assert text.count(old) >= 1, f"{path.name}: {old!r}"
    path.write_text(text.replace(old, new, 1))


swap(judge / "Model.cs", "public class Db(DbContextOptions<Db> options) : DbContext(options)\n{\n",
     """public class Db(DbContextOptions<Db> options) : DbContext(options)
{
    public static bool GateOn;
    static readonly Barrier Gate = new(2);
    public override Task<int> SaveChangesAsync(CancellationToken ct = default)
    {
        if (GateOn && !Gate.SignalAndWait(10000)) throw new TimeoutException("gate");
        return base.SaveChangesAsync(ct);
    }
""")
swap(judge / "Program.cs", "WaitAsync(TimeSpan.FromSeconds(30))", "WaitAsync(TimeSpan.FromSeconds(120))")
swap(judge / "Program.cs", 'await Seed("race");', 'if (Environment.GetEnvironmentVariable("B2_NOSEED") != "1") await Seed("race");\n    Db.GateOn = Environment.GetEnvironmentVariable("B2_GATE") == "1";')
swap(judge / "Program.cs", "catch (Exception e) { return",
     'catch (Exception e) { if (Db.GateOn) Console.Error.WriteLine("EFDB " + e.GetBaseException().Message); return')
swap(out / "src/conv_db.rs", "        if order.is_empty() {\n            return Ok(0);\n        }\n",
     "        if order.is_empty() {\n            return Ok(0);\n        }\n        crate::b2_gate();\n")
# The driver gives a request 20 s: longer than the 30 s command timeout is needed here.
swap(main, "from_secs(20)", "from_secs(90)")
with main.open("a") as f:
    f.write('''
pub fn b2_gate() {
    static GATE: std::sync::LazyLock<std::sync::Barrier> = std::sync::LazyLock::new(|| std::sync::Barrier::new(2));
    if std::env::var("B2_GATE").is_ok_and(|v| v == "1") {
        tokio::task::block_in_place(|| GATE.wait());
    }
}
''')
