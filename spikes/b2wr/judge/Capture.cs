// Records what EF sends: statement text in order, parameter types, transaction steps.
using System.Data;
using System.Data.Common;
using Microsoft.EntityFrameworkCore.Diagnostics;

internal sealed class Capture : DbCommandInterceptor, IDbTransactionInterceptor
{
    public readonly List<string> Lines = [];

    private void Say(DbCommand c)
    {
        var text = string.Join(" ", c.CommandText.Split(['\r', '\n'], StringSplitOptions.RemoveEmptyEntries).Select(x => x.Trim()));
        var types = c.Parameters.Cast<DbParameter>()
            .Select(p => $"{p.ParameterName}:{p.DbType}{(p.Value is null or DBNull ? "=null" : "")}");
        Lines.Add($"{text}  [{string.Join(", ", types)}]");
    }

    public override InterceptionResult<DbDataReader> ReaderExecuting(DbCommand command, CommandEventData e, InterceptionResult<DbDataReader> result) { Say(command); return result; }
    public override InterceptionResult<int> NonQueryExecuting(DbCommand command, CommandEventData e, InterceptionResult<int> result) { Say(command); return result; }
    public override InterceptionResult<object> ScalarExecuting(DbCommand command, CommandEventData e, InterceptionResult<object> result) { Say(command); return result; }
    public override ValueTask<InterceptionResult<DbDataReader>> ReaderExecutingAsync(DbCommand command, CommandEventData e, InterceptionResult<DbDataReader> result, CancellationToken t = default) => new(ReaderExecuting(command, e, result));
    public override ValueTask<InterceptionResult<int>> NonQueryExecutingAsync(DbCommand command, CommandEventData e, InterceptionResult<int> result, CancellationToken t = default) => new(NonQueryExecuting(command, e, result));
    public override ValueTask<InterceptionResult<object>> ScalarExecutingAsync(DbCommand command, CommandEventData e, InterceptionResult<object> result, CancellationToken t = default) => new(ScalarExecuting(command, e, result));

    public ValueTask<DbTransaction> TransactionStartedAsync(DbConnection c, TransactionEndEventData e, DbTransaction r, CancellationToken t = default) => new(r);
    public DbTransaction TransactionStarted(DbConnection c, TransactionEndEventData e, DbTransaction r) { Lines.Add($"BEGIN {r.IsolationLevel}"); return r; }
    public ValueTask<DbTransaction> TransactionStartedAsync(DbConnection c, TransactionEndEventData e, DbTransaction r) => new(TransactionStarted(c, e, r));
    ValueTask<DbTransaction> IDbTransactionInterceptor.TransactionStartedAsync(DbConnection c, TransactionEndEventData e, DbTransaction r, CancellationToken t) => new(TransactionStarted(c, e, r));
    public void TransactionCommitted(DbTransaction tx, TransactionEndEventData e) => Lines.Add("COMMIT");
    public Task TransactionCommittedAsync(DbTransaction tx, TransactionEndEventData e, CancellationToken t = default) { TransactionCommitted(tx, e); return Task.CompletedTask; }
    public void TransactionRolledBack(DbTransaction tx, TransactionEndEventData e) => Lines.Add("ROLLBACK");
    public Task TransactionRolledBackAsync(DbTransaction tx, TransactionEndEventData e, CancellationToken t = default) { TransactionRolledBack(tx, e); return Task.CompletedTask; }
    public void CreatedSavepoint(DbTransaction tx, TransactionEventData e) => Lines.Add("SAVEPOINT");
    public Task CreatedSavepointAsync(DbTransaction tx, TransactionEventData e, CancellationToken t = default) { CreatedSavepoint(tx, e); return Task.CompletedTask; }
    public void RolledBackToSavepoint(DbTransaction tx, TransactionEventData e) => Lines.Add("ROLLBACK TO SAVEPOINT");
    public Task RolledBackToSavepointAsync(DbTransaction tx, TransactionEventData e, CancellationToken t = default) { RolledBackToSavepoint(tx, e); return Task.CompletedTask; }
    public void ReleasedSavepoint(DbTransaction tx, TransactionEventData e) => Lines.Add("RELEASE SAVEPOINT");
    public Task ReleasedSavepointAsync(DbTransaction tx, TransactionEventData e, CancellationToken t = default) { ReleasedSavepoint(tx, e); return Task.CompletedTask; }
}
