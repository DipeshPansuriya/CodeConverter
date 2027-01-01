// The converted side: one case per process, `main <case>`. Written for cases.tsv; each
// function sits between markers so run.sh can set aside one that no longer compiles.
use crate::conv_runtime::{AppError, AppResult, Scope};
use crate::Writes::{CatalogWrites, ConduitWrites, OrderWrites, ShopWrites, TodoWrites};

#[allow(dead_code)]
fn list(v: &[i32]) -> String {
    v.iter().map(ToString::to_string).collect::<Vec<_>>().join(",")
}
#[allow(dead_code)]
fn texts(v: &[String]) -> String {
    v.iter().map(|x| format!("'{x}'")).collect::<Vec<_>>().join(",")
}
#[allow(dead_code)]
fn text(v: &Option<String>) -> String {
    v.as_ref().map_or_else(|| "<null>".to_owned(), |x| format!("'{x}'"))
}
#[allow(dead_code)]
fn sample(v: &crate::Model::Sample) -> String {
    format!(
        "{}|'{}'|{}|{}|{}|{}|{}|{}",
        v.Id,
        v.Text,
        text(&v.Note),
        text(&v.Code),
        v.Count,
        v.Amount,
        v.At.format("%Y-%m-%d %H:%M:%S%.6f"),
        v.Loose.map_or_else(|| "<null>".to_owned(), |x| x.format("%Y-%m-%d %H:%M:%S%.6f").to_string())
    )
}
#[allow(dead_code)]
fn gadget(v: &crate::Model::Gadget) -> String {
    format!(
        "{}|'{}'|'{}'|{}|{}|{}",
        v.Id,
        v.Name,
        v.Status,
        v.Qty,
        v.Made.format("%Y-%m-%d %H:%M:%S%.6f"),
        v.Total
    )
}

// The verdict's error line, from the .NET name kept in the converted error.
fn kind(e: &AppError) -> String {
    let all = format!("{e:?}");
    if all.contains("BE-X") {
        return "refused".to_owned();
    }
    if all.contains("has already been taken") {
        let field = if all.contains("email") { "email" } else { "username" };
        return format!("AppError {field} has already been taken");
    }
    ["DbUpdateConcurrencyException", "DbUpdateException", "InvalidOperationException"]
        .iter()
        .find(|name| all.contains(*name))
        .map_or(all.replace('\n', " "), |name| (*name).to_owned())
}

fn say(result: AppResult<String>) {
    match result {
        Ok(v) => println!("return: {v}\nerror: none"),
        Err(e) => println!("return: -\nerror: {}", kind(&e)),
    }
}

#[allow(dead_code)]
fn not_built() {
    println!("return: -\nerror: not built (driver does not compile)");
}
//@case AddOne
#[allow(non_snake_case)]
async fn AddOne() {
    say(async {
        let mut c = ShopWrites::conv_new(&Scope::default())?;
        let v = c.AddOne().await?;
        AppResult::Ok(list(&v))
    }
    .await);
}
//@end AddOne
//@case AddGraph
#[allow(non_snake_case)]
async fn AddGraph() {
    say(async {
        let mut c = ShopWrites::conv_new(&Scope::default())?;
        let v = c.AddGraph().await?;
        AppResult::Ok(list(&v))
    }
    .await);
}
//@end AddGraph
//@case AddNewParent
#[allow(non_snake_case)]
async fn AddNewParent() {
    say(async {
        let mut c = ShopWrites::conv_new(&Scope::default())?;
        let v = c.AddNewParent().await?;
        AppResult::Ok(list(&v))
    }
    .await);
}
//@end AddNewParent
//@case AddMany
#[allow(non_snake_case)]
async fn AddMany() {
    say(async {
        let mut c = ShopWrites::conv_new(&Scope::default())?;
        let v = c.AddMany().await?;
        AppResult::Ok(list(&v))
    }
    .await);
}
//@end AddMany
//@case AddMixedKinds
#[allow(non_snake_case)]
async fn AddMixedKinds() {
    say(async {
        let mut c = ShopWrites::conv_new(&Scope::default())?;
        let v = c.AddMixedKinds().await?;
        AppResult::Ok(list(&v))
    }
    .await);
}
//@end AddMixedKinds
//@case JoinAddRemove
#[allow(non_snake_case)]
async fn JoinAddRemove() {
    say(async {
        let mut c = ShopWrites::conv_new(&Scope::default())?;
        let v = c.JoinAddRemove().await?;
        AppResult::Ok(v.to_string())
    }
    .await);
}
//@end JoinAddRemove
//@case ChangeOne
#[allow(non_snake_case)]
async fn ChangeOne() {
    say(async {
        let mut c = ShopWrites::conv_new(&Scope::default())?;
        let v = c.ChangeOne().await?;
        AppResult::Ok(v.to_string())
    }
    .await);
}
//@end ChangeOne
//@case ChangeNothing
#[allow(non_snake_case)]
async fn ChangeNothing() {
    say(async {
        let mut c = ShopWrites::conv_new(&Scope::default())?;
        let v = c.ChangeNothing().await?;
        AppResult::Ok(v.to_string())
    }
    .await);
}
//@end ChangeNothing
//@case AssignSame
#[allow(non_snake_case)]
async fn AssignSame() {
    say(async {
        let mut c = ShopWrites::conv_new(&Scope::default())?;
        let v = c.AssignSame().await?;
        AppResult::Ok(v.to_string())
    }
    .await);
}
//@end AssignSame
//@case ChangeAndBack
#[allow(non_snake_case)]
async fn ChangeAndBack() {
    say(async {
        let mut c = ShopWrites::conv_new(&Scope::default())?;
        let v = c.ChangeAndBack().await?;
        AppResult::Ok(v.to_string())
    }
    .await);
}
//@end ChangeAndBack
//@case SetNull
#[allow(non_snake_case)]
async fn SetNull() {
    say(async {
        let mut c = ShopWrites::conv_new(&Scope::default())?;
        let v = c.SetNull().await?;
        AppResult::Ok(v.to_string())
    }
    .await);
}
//@end SetNull
//@case MoveByNavigation
#[allow(non_snake_case)]
async fn MoveByNavigation() {
    say(async {
        let mut c = ShopWrites::conv_new(&Scope::default())?;
        let v = c.MoveByNavigation().await?;
        AppResult::Ok(list(&v))
    }
    .await);
}
//@end MoveByNavigation
//@case RemoveOne
#[allow(non_snake_case)]
async fn RemoveOne() {
    say(async {
        let mut c = ShopWrites::conv_new(&Scope::default())?;
        let v = c.RemoveOne().await?;
        AppResult::Ok(v.to_string())
    }
    .await);
}
//@end RemoveOne
//@case CascadeByDatabase
#[allow(non_snake_case)]
async fn CascadeByDatabase() {
    say(async {
        let mut c = ShopWrites::conv_new(&Scope::default())?;
        let v = c.CascadeByDatabase().await?;
        AppResult::Ok(v.to_string())
    }
    .await);
}
//@end CascadeByDatabase
//@case CascadeLoaded
#[allow(non_snake_case)]
async fn CascadeLoaded() {
    say(async {
        let mut c = ShopWrites::conv_new(&Scope::default())?;
        let v = c.CascadeLoaded().await?;
        AppResult::Ok(v.to_string())
    }
    .await);
}
//@end CascadeLoaded
//@case CascadeByClient
#[allow(non_snake_case)]
async fn CascadeByClient() {
    say(async {
        let mut c = ShopWrites::conv_new(&Scope::default())?;
        let v = c.CascadeByClient().await?;
        AppResult::Ok(v.to_string())
    }
    .await);
}
//@end CascadeByClient
//@case CascadeClientNotLoaded
#[allow(non_snake_case)]
async fn CascadeClientNotLoaded() {
    say(async {
        let mut c = ShopWrites::conv_new(&Scope::default())?;
        let v = c.CascadeClientNotLoaded().await?;
        AppResult::Ok(v.to_string())
    }
    .await);
}
//@end CascadeClientNotLoaded
//@case OptionalChildrenSetNull
#[allow(non_snake_case)]
async fn OptionalChildrenSetNull() {
    say(async {
        let mut c = ShopWrites::conv_new(&Scope::default())?;
        let v = c.OptionalChildrenSetNull().await?;
        AppResult::Ok(v.to_string())
    }
    .await);
}
//@end OptionalChildrenSetNull
//@case RestrictedDelete
#[allow(non_snake_case)]
async fn RestrictedDelete() {
    say(async {
        let mut c = ShopWrites::conv_new(&Scope::default())?;
        let v = c.RestrictedDelete().await?;
        AppResult::Ok(v.to_string())
    }
    .await);
}
//@end RestrictedDelete
//@case RestrictedDeleteLoaded
#[allow(non_snake_case)]
async fn RestrictedDeleteLoaded() {
    say(async {
        let mut c = ShopWrites::conv_new(&Scope::default())?;
        let v = c.RestrictedDeleteLoaded().await?;
        AppResult::Ok(v.to_string())
    }
    .await);
}
//@end RestrictedDeleteLoaded
//@case OrphanRemoved
#[allow(non_snake_case)]
async fn OrphanRemoved() {
    say(async {
        let mut c = ShopWrites::conv_new(&Scope::default())?;
        let v = c.OrphanRemoved().await?;
        AppResult::Ok(v.to_string())
    }
    .await);
}
//@end OrphanRemoved
//@case ChildWithoutParent
#[allow(non_snake_case)]
async fn ChildWithoutParent() {
    say(async {
        let mut c = ShopWrites::conv_new(&Scope::default())?;
        let v = c.ChildWithoutParent().await?;
        AppResult::Ok(v.to_string())
    }
    .await);
}
//@end ChildWithoutParent
//@case ForeignKeyViolation
#[allow(non_snake_case)]
async fn ForeignKeyViolation() {
    say(async {
        let mut c = ShopWrites::conv_new(&Scope::default())?;
        let v = c.ForeignKeyViolation().await?;
        AppResult::Ok(v.to_string())
    }
    .await);
}
//@end ForeignKeyViolation
//@case RemoveThenAddSameKey
#[allow(non_snake_case)]
async fn RemoveThenAddSameKey() {
    say(async {
        let mut c = ShopWrites::conv_new(&Scope::default())?;
        let v = c.RemoveThenAddSameKey().await?;
        AppResult::Ok(v.to_string())
    }
    .await);
}
//@end RemoveThenAddSameKey
//@case AddSameKeyTwice
#[allow(non_snake_case)]
async fn AddSameKeyTwice() {
    say(async {
        let mut c = ShopWrites::conv_new(&Scope::default())?;
        let v = c.AddSameKeyTwice().await?;
        AppResult::Ok(v.to_string())
    }
    .await);
}
//@end AddSameKeyTwice
//@case LoadedTwice
#[allow(non_snake_case)]
async fn LoadedTwice() {
    say(async {
        let mut c = ShopWrites::conv_new(&Scope::default())?;
        let v = c.LoadedTwice().await?;
        AppResult::Ok(texts(&v))
    }
    .await);
}
//@end LoadedTwice
//@case QueryAfterChange
#[allow(non_snake_case)]
async fn QueryAfterChange() {
    say(async {
        let mut c = ShopWrites::conv_new(&Scope::default())?;
        let v = c.QueryAfterChange().await?;
        AppResult::Ok(texts(&v))
    }
    .await);
}
//@end QueryAfterChange
//@case NoTrackingChange
#[allow(non_snake_case)]
async fn NoTrackingChange() {
    say(async {
        let mut c = ShopWrites::conv_new(&Scope::default())?;
        let v = c.NoTrackingChange().await?;
        AppResult::Ok(v.to_string())
    }
    .await);
}
//@end NoTrackingChange
//@case UpdateDetached
#[allow(non_snake_case)]
async fn UpdateDetached() {
    say(async {
        let mut c = ShopWrites::conv_new(&Scope::default())?;
        let v = c.UpdateDetached().await?;
        AppResult::Ok(v.to_string())
    }
    .await);
}
//@end UpdateDetached
//@case UpdateMissing
#[allow(non_snake_case)]
async fn UpdateMissing() {
    say(async {
        let mut c = ShopWrites::conv_new(&Scope::default())?;
        let v = c.UpdateMissing().await?;
        AppResult::Ok(v.to_string())
    }
    .await);
}
//@end UpdateMissing
//@case UpdateWithoutKey
#[allow(non_snake_case)]
async fn UpdateWithoutKey() {
    say(async {
        let mut c = ShopWrites::conv_new(&Scope::default())?;
        let v = c.UpdateWithoutKey().await?;
        AppResult::Ok(list(&v))
    }
    .await);
}
//@end UpdateWithoutKey
//@case UpdateTracked
#[allow(non_snake_case)]
async fn UpdateTracked() {
    say(async {
        let mut c = ShopWrites::conv_new(&Scope::default())?;
        let v = c.UpdateTracked().await?;
        AppResult::Ok(v.to_string())
    }
    .await);
}
//@end UpdateTracked
//@case AttachThenChange
#[allow(non_snake_case)]
async fn AttachThenChange() {
    say(async {
        let mut c = ShopWrites::conv_new(&Scope::default())?;
        let v = c.AttachThenChange().await?;
        AppResult::Ok(v.to_string())
    }
    .await);
}
//@end AttachThenChange
//@case TwoSaves
#[allow(non_snake_case)]
async fn TwoSaves() {
    say(async {
        let mut c = ShopWrites::conv_new(&Scope::default())?;
        let v = c.TwoSaves().await?;
        AppResult::Ok(list(&v))
    }
    .await);
}
//@end TwoSaves
//@case FailHalfway
#[allow(non_snake_case)]
async fn FailHalfway() {
    say(async {
        let mut c = ShopWrites::conv_new(&Scope::default())?;
        let v = c.FailHalfway().await?;
        AppResult::Ok(v.to_string())
    }
    .await);
}
//@end FailHalfway
//@case SaveAgainAfterFailure
#[allow(non_snake_case)]
async fn SaveAgainAfterFailure() {
    say(async {
        let mut c = ShopWrites::conv_new(&Scope::default())?;
        let v = c.SaveAgainAfterFailure().await?;
        AppResult::Ok(list(&v))
    }
    .await);
}
//@end SaveAgainAfterFailure
//@case OtherChangesOtherColumn
#[allow(non_snake_case)]
async fn OtherChangesOtherColumn() {
    say(async {
        let mut c = ShopWrites::conv_new(&Scope::default())?;
        let v = c.OtherChangesOtherColumn().await?;
        AppResult::Ok(v.to_string())
    }
    .await);
}
//@end OtherChangesOtherColumn
//@case OtherChangesSameColumn
#[allow(non_snake_case)]
async fn OtherChangesSameColumn() {
    say(async {
        let mut c = ShopWrites::conv_new(&Scope::default())?;
        let v = c.OtherChangesSameColumn().await?;
        AppResult::Ok(v.to_string())
    }
    .await);
}
//@end OtherChangesSameColumn
//@case OtherDeletesThenUpdate
#[allow(non_snake_case)]
async fn OtherDeletesThenUpdate() {
    say(async {
        let mut c = ShopWrites::conv_new(&Scope::default())?;
        let v = c.OtherDeletesThenUpdate().await?;
        AppResult::Ok(v.to_string())
    }
    .await);
}
//@end OtherDeletesThenUpdate
//@case OtherDeletesThenDelete
#[allow(non_snake_case)]
async fn OtherDeletesThenDelete() {
    say(async {
        let mut c = ShopWrites::conv_new(&Scope::default())?;
        let v = c.OtherDeletesThenDelete().await?;
        AppResult::Ok(v.to_string())
    }
    .await);
}
//@end OtherDeletesThenDelete
//@case TokenUpdate
#[allow(non_snake_case)]
async fn TokenUpdate() {
    say(async {
        let mut c = ShopWrites::conv_new(&Scope::default())?;
        let v = c.TokenUpdate().await?;
        AppResult::Ok(v.to_string())
    }
    .await);
}
//@end TokenUpdate
//@case TokenConflict
#[allow(non_snake_case)]
async fn TokenConflict() {
    say(async {
        let mut c = ShopWrites::conv_new(&Scope::default())?;
        let v = c.TokenConflict().await?;
        AppResult::Ok(v.to_string())
    }
    .await);
}
//@end TokenConflict
//@case TransactionCommit
#[allow(non_snake_case)]
async fn TransactionCommit() {
    say(async {
        let mut c = ShopWrites::conv_new(&Scope::default())?;
        let v = c.TransactionCommit().await?;
        AppResult::Ok(list(&v))
    }
    .await);
}
//@end TransactionCommit
//@case TransactionRollback
#[allow(non_snake_case)]
async fn TransactionRollback() {
    say(async {
        let mut c = ShopWrites::conv_new(&Scope::default())?;
        let v = c.TransactionRollback().await?;
        AppResult::Ok(list(&v))
    }
    .await);
}
//@end TransactionRollback
//@case ThrowAfterSave
#[allow(non_snake_case)]
async fn ThrowAfterSave() {
    say(async {
        let mut c = ShopWrites::conv_new(&Scope::default())?;
        let v = c.ThrowAfterSave().await?;
        AppResult::Ok(v.to_string())
    }
    .await);
}
//@end ThrowAfterSave
//@case ReadAfterSaveInTransaction
#[allow(non_snake_case)]
async fn ReadAfterSaveInTransaction() {
    say(async {
        let mut c = ShopWrites::conv_new(&Scope::default())?;
        let v = c.ReadAfterSaveInTransaction().await?;
        AppResult::Ok(list(&v))
    }
    .await);
}
//@end ReadAfterSaveInTransaction
//@case FailInsideTransaction
#[allow(non_snake_case)]
async fn FailInsideTransaction() {
    say(async {
        let mut c = ShopWrites::conv_new(&Scope::default())?;
        let v = c.FailInsideTransaction().await?;
        AppResult::Ok(v.to_string())
    }
    .await);
}
//@end FailInsideTransaction
//@case BulkUpdate
#[allow(non_snake_case)]
async fn BulkUpdate() {
    say(async {
        let mut c = ShopWrites::conv_new(&Scope::default())?;
        let v = c.BulkUpdate().await?;
        AppResult::Ok(texts(&v))
    }
    .await);
}
//@end BulkUpdate
//@case BulkDelete
#[allow(non_snake_case)]
async fn BulkDelete() {
    say(async {
        let mut c = ShopWrites::conv_new(&Scope::default())?;
        let v = c.BulkDelete().await?;
        AppResult::Ok(v.to_string())
    }
    .await);
}
//@end BulkDelete
//@case DefaultsFromDatabase
#[allow(non_snake_case)]
async fn DefaultsFromDatabase() {
    say(async {
        let mut c = ShopWrites::conv_new(&Scope::default())?;
        let v = c.DefaultsFromDatabase().await?;
        AppResult::Ok(gadget(&v))
    }
    .await);
}
//@end DefaultsFromDatabase
//@case DefaultOverridden
#[allow(non_snake_case)]
async fn DefaultOverridden() {
    say(async {
        let mut c = ShopWrites::conv_new(&Scope::default())?;
        let v = c.DefaultOverridden().await?;
        AppResult::Ok(gadget(&v))
    }
    .await);
}
//@end DefaultOverridden
//@case ComputedAfterUpdate
#[allow(non_snake_case)]
async fn ComputedAfterUpdate() {
    say(async {
        let mut c = ShopWrites::conv_new(&Scope::default())?;
        let v = c.ComputedAfterUpdate().await?;
        AppResult::Ok(list(&v))
    }
    .await);
}
//@end ComputedAfterUpdate
//@case TooLong
#[allow(non_snake_case)]
async fn TooLong() {
    say(async {
        let mut c = ShopWrites::conv_new(&Scope::default())?;
        let v = c.TooLong().await?;
        AppResult::Ok(v.to_string())
    }
    .await);
}
//@end TooLong
//@case DecimalRounding
#[allow(non_snake_case)]
async fn DecimalRounding() {
    say(async {
        let mut c = ShopWrites::conv_new(&Scope::default())?;
        let v = c.DecimalRounding().await?;
        AppResult::Ok(sample(&v))
    }
    .await);
}
//@end DecimalRounding
//@case DecimalScale
#[allow(non_snake_case)]
async fn DecimalScale() {
    say(async {
        let mut c = ShopWrites::conv_new(&Scope::default())?;
        let v = c.DecimalScale().await?;
        AppResult::Ok(v.to_string())
    }
    .await);
}
//@end DecimalScale
//@case DateUtc
#[allow(non_snake_case)]
async fn DateUtc() {
    say(async {
        let mut c = ShopWrites::conv_new(&Scope::default())?;
        let v = c.DateUtc().await?;
        AppResult::Ok(sample(&v))
    }
    .await);
}
//@end DateUtc
//@case DateUnspecified
#[allow(non_snake_case)]
async fn DateUnspecified() {
    say(async {
        let mut c = ShopWrites::conv_new(&Scope::default())?;
        let v = c.DateUnspecified().await?;
        AppResult::Ok(v.to_string())
    }
    .await);
}
//@end DateUnspecified
//@case NullAndEmpty
#[allow(non_snake_case)]
async fn NullAndEmpty() {
    say(async {
        let mut c = ShopWrites::conv_new(&Scope::default())?;
        let v = c.NullAndEmpty().await?;
        AppResult::Ok(list(&v))
    }
    .await);
}
//@end NullAndEmpty
//@case NonLatin
#[allow(non_snake_case)]
async fn NonLatin() {
    say(async {
        let mut c = ShopWrites::conv_new(&Scope::default())?;
        let v = c.NonLatin().await?;
        AppResult::Ok(sample(&v))
    }
    .await);
}
//@end NonLatin
//@case OverrideSaves
#[allow(non_snake_case)]
async fn OverrideSaves() {
    say(async {
        let mut c = ConduitWrites::conv_new(&Scope::default())?;
        let v = c.OverrideSaves().await?;
        AppResult::Ok(list(&v))
    }
    .await);
}
//@end OverrideSaves
//@case UniqueMapped
#[allow(non_snake_case)]
async fn UniqueMapped() {
    say(async {
        let mut c = ConduitWrites::conv_new(&Scope::default())?;
        let v = c.UniqueMapped().await?;
        AppResult::Ok(v.to_string())
    }
    .await);
}
//@end UniqueMapped
//@case UniqueMappedOnUpdate
#[allow(non_snake_case)]
async fn UniqueMappedOnUpdate() {
    say(async {
        let mut c = ConduitWrites::conv_new(&Scope::default())?;
        let v = c.UniqueMappedOnUpdate().await?;
        AppResult::Ok(v.to_string())
    }
    .await);
}
//@end UniqueMappedOnUpdate
//@case UniqueNotMapped
#[allow(non_snake_case)]
async fn UniqueNotMapped() {
    say(async {
        let mut c = ConduitWrites::conv_new(&Scope::default())?;
        let v = c.UniqueNotMapped().await?;
        AppResult::Ok(v.to_string())
    }
    .await);
}
//@end UniqueNotMapped
//@case AuditAdd
#[allow(non_snake_case)]
async fn AuditAdd() {
    say(async {
        let mut c = TodoWrites::conv_new(&Scope::default())?;
        let v = c.AuditAdd().await?;
        AppResult::Ok(texts(&v))
    }
    .await);
}
//@end AuditAdd
//@case AuditUpdate
#[allow(non_snake_case)]
async fn AuditUpdate() {
    say(async {
        let mut c = TodoWrites::conv_new(&Scope::default())?;
        let v = c.AuditUpdate().await?;
        AppResult::Ok(v.to_string())
    }
    .await);
}
//@end AuditUpdate
//@case AuditNoChange
#[allow(non_snake_case)]
async fn AuditNoChange() {
    say(async {
        let mut c = TodoWrites::conv_new(&Scope::default())?;
        let v = c.AuditNoChange().await?;
        AppResult::Ok(v.to_string())
    }
    .await);
}
//@end AuditNoChange
//@case EventBeforeSave
#[allow(non_snake_case)]
async fn EventBeforeSave() {
    say(async {
        let mut c = TodoWrites::conv_new(&Scope::default())?;
        let v = c.EventBeforeSave().await?;
        AppResult::Ok(v.to_string())
    }
    .await);
}
//@end EventBeforeSave
//@case EventBeforeSaveFails
#[allow(non_snake_case)]
async fn EventBeforeSaveFails() {
    say(async {
        let mut c = TodoWrites::conv_new(&Scope::default())?;
        let v = c.EventBeforeSaveFails().await?;
        AppResult::Ok(v.to_string())
    }
    .await);
}
//@end EventBeforeSaveFails
//@case EventAfterSave
#[allow(non_snake_case)]
async fn EventAfterSave() {
    say(async {
        let mut c = OrderWrites::conv_new(&Scope::default())?;
        let v = c.EventAfterSave().await?;
        AppResult::Ok(v.to_string())
    }
    .await);
}
//@end EventAfterSave
//@case EventAfterSaveFails
#[allow(non_snake_case)]
async fn EventAfterSaveFails() {
    say(async {
        let mut c = OrderWrites::conv_new(&Scope::default())?;
        let v = c.EventAfterSaveFails().await?;
        AppResult::Ok(v.to_string())
    }
    .await);
}
//@end EventAfterSaveFails
//@case HiLoIds
#[allow(non_snake_case)]
async fn HiLoIds() {
    say(async {
        let mut c = CatalogWrites::conv_new(&Scope::default())?;
        let v = c.HiLoIds().await?;
        AppResult::Ok(list(&v))
    }
    .await);
}
//@end HiLoIds
#[tokio::main]
async fn main() {
    match std::env::args().nth(1).unwrap_or_default().as_str() {
        "AddOne" => AddOne().await,
        "AddGraph" => AddGraph().await,
        "AddNewParent" => AddNewParent().await,
        "AddMany" => AddMany().await,
        "AddMixedKinds" => AddMixedKinds().await,
        "JoinAddRemove" => JoinAddRemove().await,
        "ChangeOne" => ChangeOne().await,
        "ChangeNothing" => ChangeNothing().await,
        "AssignSame" => AssignSame().await,
        "ChangeAndBack" => ChangeAndBack().await,
        "SetNull" => SetNull().await,
        "MoveByNavigation" => MoveByNavigation().await,
        "RemoveOne" => RemoveOne().await,
        "CascadeByDatabase" => CascadeByDatabase().await,
        "CascadeLoaded" => CascadeLoaded().await,
        "CascadeByClient" => CascadeByClient().await,
        "CascadeClientNotLoaded" => CascadeClientNotLoaded().await,
        "OptionalChildrenSetNull" => OptionalChildrenSetNull().await,
        "RestrictedDelete" => RestrictedDelete().await,
        "RestrictedDeleteLoaded" => RestrictedDeleteLoaded().await,
        "OrphanRemoved" => OrphanRemoved().await,
        "ChildWithoutParent" => ChildWithoutParent().await,
        "ForeignKeyViolation" => ForeignKeyViolation().await,
        "RemoveThenAddSameKey" => RemoveThenAddSameKey().await,
        "AddSameKeyTwice" => AddSameKeyTwice().await,
        "LoadedTwice" => LoadedTwice().await,
        "QueryAfterChange" => QueryAfterChange().await,
        "NoTrackingChange" => NoTrackingChange().await,
        "UpdateDetached" => UpdateDetached().await,
        "UpdateMissing" => UpdateMissing().await,
        "UpdateWithoutKey" => UpdateWithoutKey().await,
        "UpdateTracked" => UpdateTracked().await,
        "AttachThenChange" => AttachThenChange().await,
        "TwoSaves" => TwoSaves().await,
        "FailHalfway" => FailHalfway().await,
        "SaveAgainAfterFailure" => SaveAgainAfterFailure().await,
        "OtherChangesOtherColumn" => OtherChangesOtherColumn().await,
        "OtherChangesSameColumn" => OtherChangesSameColumn().await,
        "OtherDeletesThenUpdate" => OtherDeletesThenUpdate().await,
        "OtherDeletesThenDelete" => OtherDeletesThenDelete().await,
        "TokenUpdate" => TokenUpdate().await,
        "TokenConflict" => TokenConflict().await,
        "TransactionCommit" => TransactionCommit().await,
        "TransactionRollback" => TransactionRollback().await,
        "ThrowAfterSave" => ThrowAfterSave().await,
        "ReadAfterSaveInTransaction" => ReadAfterSaveInTransaction().await,
        "FailInsideTransaction" => FailInsideTransaction().await,
        "BulkUpdate" => BulkUpdate().await,
        "BulkDelete" => BulkDelete().await,
        "DefaultsFromDatabase" => DefaultsFromDatabase().await,
        "DefaultOverridden" => DefaultOverridden().await,
        "ComputedAfterUpdate" => ComputedAfterUpdate().await,
        "TooLong" => TooLong().await,
        "DecimalRounding" => DecimalRounding().await,
        "DecimalScale" => DecimalScale().await,
        "DateUtc" => DateUtc().await,
        "DateUnspecified" => DateUnspecified().await,
        "NullAndEmpty" => NullAndEmpty().await,
        "NonLatin" => NonLatin().await,
        "OverrideSaves" => OverrideSaves().await,
        "UniqueMapped" => UniqueMapped().await,
        "UniqueMappedOnUpdate" => UniqueMappedOnUpdate().await,
        "UniqueNotMapped" => UniqueNotMapped().await,
        "AuditAdd" => AuditAdd().await,
        "AuditUpdate" => AuditUpdate().await,
        "AuditNoChange" => AuditNoChange().await,
        "EventBeforeSave" => EventBeforeSave().await,
        "EventBeforeSaveFails" => EventBeforeSaveFails().await,
        "EventAfterSave" => EventAfterSave().await,
        "EventAfterSaveFails" => EventAfterSaveFails().await,
        "HiLoIds" => HiLoIds().await,
        other => panic!("no case {other}"),
    }
}
