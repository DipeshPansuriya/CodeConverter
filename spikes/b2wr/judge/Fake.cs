// SQL Server has no server here: nothing is opened, EF gets made-up answers, and only
// the statement text is kept. A case stops where a made-up answer is not enough.
#if SQLSERVER
using System.Collections;
using System.Data;
using System.Data.Common;
using Microsoft.EntityFrameworkCore.Diagnostics;

internal sealed class NoConnection : DbConnectionInterceptor
{
    public override InterceptionResult ConnectionOpening(DbConnection c, ConnectionEventData e, InterceptionResult r) => InterceptionResult.Suppress();
    public override ValueTask<InterceptionResult> ConnectionOpeningAsync(DbConnection c, ConnectionEventData e, InterceptionResult r, CancellationToken t = default) => new(InterceptionResult.Suppress());
}

internal sealed class NoTransaction : IDbTransactionInterceptor
{
    public ValueTask<InterceptionResult<DbTransaction>> TransactionStartingAsync(DbConnection c, TransactionStartingEventData e, InterceptionResult<DbTransaction> r, CancellationToken t = default) => new(InterceptionResult<DbTransaction>.SuppressWithResult(new Nothing(c)));
    public ValueTask<InterceptionResult> TransactionCommittingAsync(DbTransaction tx, TransactionEventData e, InterceptionResult r, CancellationToken t = default) => new(InterceptionResult.Suppress());
    public ValueTask<InterceptionResult> TransactionRollingBackAsync(DbTransaction tx, TransactionEventData e, InterceptionResult r, CancellationToken t = default) => new(InterceptionResult.Suppress());
    public ValueTask<InterceptionResult> CreatingSavepointAsync(DbTransaction tx, TransactionEventData e, InterceptionResult r, CancellationToken t = default) => new(InterceptionResult.Suppress());
    public ValueTask<InterceptionResult> RollingBackToSavepointAsync(DbTransaction tx, TransactionEventData e, InterceptionResult r, CancellationToken t = default) => new(InterceptionResult.Suppress());
    public ValueTask<InterceptionResult> ReleasingSavepointAsync(DbTransaction tx, TransactionEventData e, InterceptionResult r, CancellationToken t = default) => new(InterceptionResult.Suppress());

    private sealed class Nothing(DbConnection connection) : DbTransaction
    {
        public override IsolationLevel IsolationLevel => IsolationLevel.ReadCommitted;
        protected override DbConnection DbConnection => connection;
        public override void Commit() { }
        public override void Rollback() { }
    }
}

internal sealed class NoServer : DbCommandInterceptor
{
    private int next = 100;
    private InterceptionResult<DbDataReader> Reader(DbCommand c) => InterceptionResult<DbDataReader>.SuppressWithResult(new FakeReader(c.CommandText, () => next++));
    public override ValueTask<InterceptionResult<DbDataReader>> ReaderExecutingAsync(DbCommand c, CommandEventData e, InterceptionResult<DbDataReader> r, CancellationToken t = default) => new(Reader(c));
    public override ValueTask<InterceptionResult<int>> NonQueryExecutingAsync(DbCommand c, CommandEventData e, InterceptionResult<int> r, CancellationToken t = default) => new(InterceptionResult<int>.SuppressWithResult(1));
    public override ValueTask<InterceptionResult<object>> ScalarExecutingAsync(DbCommand c, CommandEventData e, InterceptionResult<object> r, CancellationToken t = default) => new(InterceptionResult<object>.SuppressWithResult((long)next++));
}

// Answers by the shape of EF's text: "OUTPUT 1" is a count of one row, a MERGE answers one
// row per tuple with its position, anything else a fresh number.
internal sealed class FakeReader(string text, Func<int> fresh) : DbDataReader
{
    private int row = -1;
    private int results;
    private int number;
    private bool Merge => text.Contains("_Position");
    private bool Count => text.Contains("OUTPUT 1") || text.Contains("COUNT(");
    public override bool Read()
    {
        if (row + 1 >= (Merge ? System.Text.RegularExpressions.Regex.Matches(text, @"@p\d+, \d+\)").Count : 1)) return false;
        row++;
        number = Count ? 1 : fresh();
        return true;
    }
    public override bool NextResult() { row = -1; return ++results < 8; }
    public override int FieldCount => 20;
    public override bool HasRows => true;
    public override bool IsClosed => false;
    public override int RecordsAffected => 1;
    public override int Depth => 0;
    public override bool IsDBNull(int i) => false;
    public override object this[int i] => number;
    public override object this[string n] => number;
    public override bool GetBoolean(int i) => false;
    public override byte GetByte(int i) => 1;
    public override long GetBytes(int i, long a, byte[]? b, int c, int d) => 0;
    public override char GetChar(int i) => 'x';
    public override long GetChars(int i, long a, char[]? b, int c, int d) => 0;
    public override string GetDataTypeName(int i) => "int";
    public override DateTime GetDateTime(int i) => new(2001, 1, 1);
    public override decimal GetDecimal(int i) => number;
    public override double GetDouble(int i) => number;
    public override Type GetFieldType(int i) => typeof(int);
    public override float GetFloat(int i) => number;
    public override Guid GetGuid(int i) => Guid.Empty;
    public override short GetInt16(int i) => (short)number;
    public override int GetInt32(int i) => Merge && i > 0 ? row : number;
    public override long GetInt64(int i) => number;
    public override string GetName(int i) => "c" + i;
    public override int GetOrdinal(string name) => 0;
    public override string GetString(int i) => "x";
    public override object GetValue(int i) => GetInt32(i);
    public override int GetValues(object[] values) => 0;
    public override IEnumerator GetEnumerator() => Array.Empty<object>().GetEnumerator();
}
#endif
