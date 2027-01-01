# Makes the built copy of conv_db.rs print what a context is asked to do. The template
# and the converter are not changed.
import sys
path = sys.argv[1]
src = open(path).read()
show = '''println!("SQL\\t{sql}{}", values.iter().map(|v| format!("\\t{}", match v {
            Val::Int(Some(x)) => x.to_string(),
            Val::Text(Some(x)) => format!("'{x}'"),
            Val::Guid(Some(x)) => x.to_string(),
            _ => "null".to_owned(),
        })).collect::<String>());
        '''
for after, add in [
    ('pub async fn execute(&self, sql: &str, values: &[Val]) -> DbResult<u64> {\n        ', show),
    ('pub async fn begin(&self, serializable: bool) -> DbResult<()> {\n        ', 'println!("BEGIN");\n        '),
    ('pub async fn commit(&self) -> DbResult<()> {\n        ', 'println!("COMMIT");\n        '),
    ('pub async fn rollback(&self) -> DbResult<()> {\n        ', 'println!("ROLLBACK");\n        '),
]:
    assert src.count(after) == 1, after
    src = src.replace(after, after + add)
open(path, 'w').write(src)
