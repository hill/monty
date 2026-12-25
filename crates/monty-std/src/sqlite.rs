//! SQLite, with values bound by name and never pasted into the SQL.

use crate::sys::path_of;
use crate::wire::{brief, entries, fail, json, json_num, text_field, to_json, SAFE_INTEGER};
use monty_vm::native::{Host, Package};
use monty_vm::value::{Json, Object};
use monty_vm::{Error, Result, Value};
use rusqlite::limits::Limit;
use rusqlite::types::{Value as Sql, ValueRef};
use rusqlite::{Connection, Rows, Statement};
use std::any::Any;
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

pub static PACKAGE: Package = Package {
    name: "sqlite",
    source: include_str!("../packages/sqlite.mt"),
    through: &[],
    natives: &[
        ("version", version),
        ("open", open),
        ("memory", memory),
        ("close", close),
        ("query", query),
        ("one", one),
        ("execute", execute),
        ("script", script),
        ("_cursor", cursor),
        ("_next", next),
        ("insert", insert),
        ("insert_all", insert_all),
        ("count", count),
        ("_schema", schema),
        ("transaction", transaction),
        ("migrate", migrate),
    ],
};

struct Db {
    /// None once closed. A cursor holds its own share, so one still being
    /// read finishes.
    connection: RefCell<Option<Rc<Connection>>>,
    /// Open transactions. Each one inside another is a savepoint.
    depth: Cell<usize>,
}

impl Object for Db {
    fn type_name(&self) -> &str {
        "Db"
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
}

impl Db {
    fn live(&self) -> Result<Rc<Connection>> {
        self.connection.borrow().clone().ok_or_else(|| Error::new("this database is closed", 0))
    }
}

fn live(value: &Value) -> Result<Rc<Connection>> {
    value.downcast::<Db>()?.live()
}

fn blame(e: rusqlite::Error, sql: &str) -> Error {
    let message = match &e {
        rusqlite::Error::SqliteFailure(_, Some(text)) => text.clone(),
        rusqlite::Error::SqlInputError { msg, .. } => msg.clone(),
        rusqlite::Error::MultipleStatement => "one statement at a time, or use script".into(),
        other => other.to_string(),
    };
    Error::new(format!("{message} in: {}", brief(sql)), 0)
}

fn bound(value: &Value) -> Result<Sql> {
    Ok(match to_json(value)? {
        Json::Null => Sql::Null,
        Json::Bool(b) => Sql::Integer(b.into()),
        Json::Number(n) => match n.as_i64() {
            Some(whole) => Sql::Integer(whole),
            None => Sql::Real(n.as_f64().unwrap_or(f64::NAN)),
        },
        Json::String(s) => Sql::Text(s),
        nested => Sql::Text(nested.to_string()),
    })
}

/// Binds every parameter of the statement, and refuses a value it has no
/// parameter for, since that is a name spelt two ways.
fn bind(statement: &mut Statement, params: &Value) -> Result<()> {
    let given = entries(params)?;
    let mut used = vec![false; given.len()];
    for i in 1..=statement.parameter_count() {
        let Some(name) = statement.parameter_name(i).map(|n| n[1..].to_string()) else {
            return Err(Error::new("this statement has a parameter with no name", 0)
                .hint("monty binds by name, as in where id = :id"));
        };
        let Some(at) = given.iter().position(|(n, _)| *n == name) else {
            return fail(format!("missing parameter {name}"));
        };
        used[at] = true;
        let value = bound(&given[at].1).map_err(|e| Error::new(format!("{name}: {}", e.message), 0))?;
        statement.raw_bind_parameter(i, value).map_err(|e| Error::new(format!("{name}: {e}"), 0))?;
    }
    match used.iter().position(|u| !u) {
        Some(at) => fail(format!("this statement has no parameter {}", given[at].0)),
        None => Ok(()),
    }
}

/// What a column was declared to hold, where SQLite's own types say less than
/// the program needs back.
#[derive(Clone, Copy, PartialEq)]
enum Declared {
    Bool,
    Json,
    Other,
}

struct Column {
    name: String,
    declared: Declared,
}

fn columns(statement: &Statement) -> Vec<Column> {
    statement
        .columns()
        .map(|c| {
            let declared = c.decl_type().unwrap_or_default().to_ascii_lowercase();
            let declared = match declared.as_str() {
                "bool" | "boolean" => Declared::Bool,
                "json" | "json text" => Declared::Json,
                _ => Declared::Other,
            };
            Column { name: c.name().to_string(), declared }
        })
        .collect()
}

fn cell(value: ValueRef, column: &Column) -> Result<Json> {
    let name = &column.name;
    Ok(match value {
        ValueRef::Null => Json::Null,
        ValueRef::Integer(n @ (0 | 1)) if column.declared == Declared::Bool => Json::Bool(n == 1),
        ValueRef::Integer(n) if n.unsigned_abs() > SAFE_INTEGER as u64 => {
            return fail(format!("{name} holds {n}, which monty cannot represent exactly"))
        }
        ValueRef::Integer(n) => Json::from(n),
        ValueRef::Real(n) => json_num(n).map_err(|_| Error::new(format!("{name} holds {n}"), 0))?,
        ValueRef::Text(bytes) => {
            let Ok(text) = std::str::from_utf8(bytes) else { return fail(format!("{name} is not UTF-8 text")) };
            let nested = (column.declared == Declared::Json).then(|| serde_json::from_str(text).ok()).flatten();
            nested.unwrap_or_else(|| Json::String(text.to_string()))
        }
        ValueRef::Blob(_) => {
            return Err(Error::new(format!("{name} holds a blob, which monty has no type for"), 0)
                .hint(format!("select hex({name}) as {name}")))
        }
    })
}

fn step(rows: &mut Rows, columns: &[Column], sql: &str) -> Result<Option<Json>> {
    let Some(row) = rows.next().map_err(|e| blame(e, sql))? else { return Ok(None) };
    let named = columns.iter().enumerate().map(|(i, c)| {
        let value = row.get_ref(i).map_err(|e| blame(e, sql))?;
        Ok((c.name.clone(), cell(value, c)?))
    });
    named.collect::<Result<_>>().map(|o| Some(Json::Object(o)))
}

/// Runs a statement and gathers at most `limit` rows.
fn gather(db: &Connection, sql: &str, params: &Value, limit: usize) -> Result<Vec<Json>> {
    let mut statement = db.prepare_cached(sql).map_err(|e| blame(e, sql))?;
    bind(&mut statement, params)?;
    let columns = columns(&statement);
    let mut rows = statement.raw_query();
    let mut out = Vec::new();
    while out.len() < limit {
        match step(&mut rows, &columns, sql)? {
            Some(row) => out.push(row),
            None => break,
        }
    }
    Ok(out)
}

/// Runs a statement to its end and counts the rows it changed.
fn run(db: &Connection, sql: &str, params: &Value) -> Result<f64> {
    let mut statement = db.prepare_cached(sql).map_err(|e| blame(e, sql))?;
    bind(&mut statement, params)?;
    // SQLite leaves the count of the last write standing after a statement
    // that writes nothing.
    let before = db.total_changes();
    let mut rows = statement.raw_query();
    while rows.next().map_err(|e| blame(e, sql))?.is_some() {}
    Ok(if db.total_changes() == before { 0.0 } else { db.changes() as f64 })
}

/// An identifier SQLite reads as a name whatever is in it.
fn quoted(name: &str) -> Result<String> {
    if name.is_empty() || name.contains('\0') {
        return fail("a table or column needs a name");
    }
    Ok(format!("\"{}\"", name.replace('"', "\"\"")))
}

fn version(_: &mut dyn Host, _: &[Value]) -> Result<Value> {
    Ok(Value::str(rusqlite::version()))
}

fn open(_: &mut dyn Host, args: &[Value]) -> Result<Value> {
    let path = args[0].as_str()?;
    match Connection::open(path_of(path)).and_then(ready) {
        Ok(db) => Ok(db),
        Err(e) => fail(format!("cannot open {path}: {e}")),
    }
}

/// `memory` declares no services, so SQL must not reach a file from it. Both
/// `attach` and `vacuum into` count against the limit on attached databases.
fn memory(_: &mut dyn Host, _: &[Value]) -> Result<Value> {
    let opened = Connection::open_in_memory().and_then(|db| {
        db.set_limit(Limit::SQLITE_LIMIT_ATTACHED, 0)?;
        ready(db)
    });
    match opened {
        Ok(db) => Ok(db),
        Err(e) => fail(format!("cannot open a database in memory: {e}")),
    }
}

fn ready(db: Connection) -> rusqlite::Result<Value> {
    db.busy_timeout(Duration::from_secs(5))?;
    db.execute_batch("pragma foreign_keys = on")?;
    Ok(Value::object(Db { connection: RefCell::new(Some(Rc::new(db))), depth: Cell::new(0) }))
}

fn close(_: &mut dyn Host, args: &[Value]) -> Result<Value> {
    args[0].downcast::<Db>()?.connection.borrow_mut().take();
    Ok(Value::Nil)
}

fn query(_: &mut dyn Host, args: &[Value]) -> Result<Value> {
    gather(&*live(&args[0])?, args[1].as_str()?, &args[2], usize::MAX).map(|rows| json(Json::Array(rows)))
}

fn one(_: &mut dyn Host, args: &[Value]) -> Result<Value> {
    let mut rows = gather(&*live(&args[0])?, args[1].as_str()?, &args[2], 1)?;
    Ok(Value::opt(rows.pop().map(json)))
}

fn execute(_: &mut dyn Host, args: &[Value]) -> Result<Value> {
    run(&*live(&args[0])?, args[1].as_str()?, &args[2]).map(Value::Num)
}

fn script(_: &mut dyn Host, args: &[Value]) -> Result<Value> {
    let sql = args[1].as_str()?;
    live(&args[0])?.execute_batch(sql).map_err(|e| blame(e, sql))?;
    Ok(Value::Nil)
}

/// Rows read as they are asked for. The fields drop in order, so the rows go
/// before the statement they borrow, and the statement before its database.
struct Cursor {
    rows: RefCell<Option<Rows<'static>>>,
    _statement: Box<Statement<'static>>,
    _db: Rc<Connection>,
    columns: Vec<Column>,
    sql: String,
}

impl Object for Cursor {
    fn type_name(&self) -> &str {
        "_Cursor"
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
}

fn cursor(_: &mut dyn Host, args: &[Value]) -> Result<Value> {
    let db = live(&args[0])?;
    let sql = args[1].as_str()?.to_string();
    let mut statement = Box::new(db.prepare(&sql).map_err(|e| blame(e, &sql))?);
    bind(&mut statement, &args[2])?;
    let columns = columns(&statement);
    // SAFETY: the statement borrows the connection behind the `Rc` and the
    // rows borrow the statement behind the `Box`. Both stay where they are
    // for as long as the cursor owns them, nothing else touches the
    // statement, and the field order drops each borrower first.
    let (rows, statement) = unsafe {
        let mut statement = std::mem::transmute::<Box<Statement<'_>>, Box<Statement<'static>>>(statement);
        let rows = std::mem::transmute::<Rows<'_>, Rows<'static>>(statement.raw_query());
        (rows, statement)
    };
    Ok(Value::object(Cursor { rows: RefCell::new(Some(rows)), _statement: statement, _db: db, columns, sql }))
}

fn next(_: &mut dyn Host, args: &[Value]) -> Result<Value> {
    let cursor: &Cursor = args[0].downcast()?;
    let mut rows = cursor.rows.borrow_mut();
    let Some(open) = &mut *rows else { return Ok(Value::Missing) };
    let row = step(open, &cursor.columns, &cursor.sql);
    // A finished cursor would otherwise hold a read lock for ever.
    if !matches!(row, Ok(Some(_))) {
        *rows = None;
    }
    Ok(Value::opt(row?.map(json)))
}

fn insert_row(db: &Connection, table: &str, row: &Value) -> Result<f64> {
    let names: Vec<String> = entries(row)?.into_iter().map(|(n, _)| n).collect();
    if names.is_empty() {
        return fail("insert wants a record with at least one field");
    }
    let columns = names.iter().map(|n| quoted(n)).collect::<Result<Vec<_>>>()?.join(", ");
    // Numbered, because a field may be called something no parameter can be.
    let places = (1..=names.len()).map(|i| format!("?{i}")).collect::<Vec<_>>().join(", ");
    let sql = format!("insert into {} ({columns}) values ({places})", quoted(table)?);
    let mut statement = db.prepare_cached(&sql).map_err(|e| blame(e, &sql))?;
    for (i, (name, value)) in entries(row)?.iter().enumerate() {
        let value = bound(value).map_err(|e| Error::new(format!("{name}: {}", e.message), 0))?;
        statement.raw_bind_parameter(i + 1, value).map_err(|e| blame(e, &sql))?;
    }
    statement.raw_execute().map(|n| n as f64).map_err(|e| blame(e, &sql))
}

fn insert(_: &mut dyn Host, args: &[Value]) -> Result<Value> {
    insert_row(&*live(&args[0])?, args[1].as_str()?, &args[2]).map(Value::Num)
}

fn insert_all(_: &mut dyn Host, args: &[Value]) -> Result<Value> {
    let db = args[0].downcast::<Db>()?;
    let connection = db.live()?;
    let (table, rows) = (args[1].as_str()?, args[2].to_values()?);
    atomically(db, || rows.iter().map(|r| insert_row(&connection, table, r)).sum::<Result<f64>>()).map(Value::Num)
}

fn count(_: &mut dyn Host, args: &[Value]) -> Result<Value> {
    let sql = format!("select count(*) from {}", quoted(args[1].as_str()?)?);
    let n: i64 = live(&args[0])?.query_row(&sql, [], |r| r.get(0)).map_err(|e| blame(e, &sql))?;
    Ok(Value::Num(n as f64))
}

fn schema(_: &mut dyn Host, args: &[Value]) -> Result<Value> {
    let sql = "select name, \"notnull\" = 1 or pk > 0 as required, lower(type) as type from pragma_table_info(:t)";
    let found = gather(&*live(&args[0])?, sql, &crate::wire::record([("t", args[1].clone())]), usize::MAX)?;
    Ok(json(Json::Array(
        found
            .into_iter()
            .map(|mut c| {
                c["required"] = Json::Bool(c["required"] == 1);
                c
            })
            .collect(),
    )))
}

/// Runs a body so that all of its work lands or none of it does. One inside
/// another is a savepoint, which undoes only its own part.
fn atomically<T>(db: &Db, body: impl FnOnce() -> Result<T>) -> Result<T> {
    let connection = db.live()?;
    let depth = db.depth.get();
    let (begin, commit, undo) = match depth {
        0 => ("begin immediate".to_string(), "commit".to_string(), "rollback".to_string()),
        n => (format!("savepoint monty_{n}"), format!("release monty_{n}"), format!("rollback to monty_{n}; release monty_{n}")),
    };
    let tell = |sql: &str| connection.execute_batch(sql).map_err(|e| blame(e, sql));
    tell(&begin)?;
    db.depth.set(depth + 1);
    let done = body().and_then(|out| tell(&commit).map(|()| out));
    db.depth.set(depth);
    if done.is_err() && !connection.is_autocommit() {
        // The body's own failure is the one worth reporting.
        let _ = tell(&undo);
    }
    done
}

fn transaction(host: &mut dyn Host, args: &[Value]) -> Result<Value> {
    let db = args[0].downcast::<Db>()?;
    atomically(db, || host.call(&args[1], &[]))
}

fn migrate(_: &mut dyn Host, args: &[Value]) -> Result<Value> {
    let db = args[0].downcast::<Db>()?;
    let connection = db.live()?;
    let setup = "create table if not exists _migrations (version integer primary key)";
    connection.execute_batch(setup).map_err(|e| blame(e, setup))?;
    let mut steps = Vec::new();
    for m in args[1].to_values()? {
        steps.push((crate::wire::field(&m, "version")?.as_count("a version")?, text_field(&m, "up")?));
    }
    steps.sort_by_key(|(version, _)| *version);
    if let Some(w) = steps.windows(2).find(|w| w[0].0 == w[1].0) {
        return fail(format!("two migrations have version {}", w[0].0));
    }
    let mut applied = 0;
    for (version, up) in steps {
        let seen = "select exists (select 1 from _migrations where version = ?1)";
        applied += atomically(db, || {
            // Asked inside the transaction, so two programs starting together
            // cannot both apply it.
            if connection.query_row(seen, [version as i64], |r| r.get(0)).map_err(|e| blame(e, seen))? {
                return Ok(0);
            }
            connection.execute_batch(&up).map_err(|e| {
                let e = blame(e, &up);
                Error::new(format!("migration {version}: {}", e.message), 0)
            })?;
            let mark = "insert into _migrations (version) values (?1)";
            connection.execute(mark, [version as i64]).map_err(|e| blame(e, mark))
        })?;
    }
    Ok(Value::Num(applied as f64))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wire::record;
    use crate::wire::tests::{as_json, TestHost};
    use serde_json::json as j;

    fn text(s: &str) -> Value {
        Value::str(s)
    }

    fn none() -> Value {
        Value::Missing
    }

    fn fresh() -> Value {
        memory(&mut TestHost::new(), &[]).unwrap()
    }

    fn sql(db: &Value, sql: &str, params: Value) -> Result<Json> {
        query(&mut TestHost::new(), &[db.clone(), text(sql), params]).map(|v| as_json(&v))
    }

    fn exec(db: &Value, sql: &str) -> f64 {
        execute(&mut TestHost::new(), &[db.clone(), text(sql), none()]).unwrap().as_num().unwrap()
    }

    fn orders() -> Value {
        let db = fresh();
        let setup = "create table orders (id text not null, total real, paid boolean, tags json);
            insert into orders values ('a', 129.5, 0, '[1]'), ('b', 12, 1, null), ('c', null, 0, 'x')";
        script(&mut TestHost::new(), &[db.clone(), text(setup)]).unwrap();
        db
    }

    #[test]
    fn rows_come_back_with_the_types_their_columns_declare() {
        assert_eq!(
            sql(&orders(), "select * from orders", none()).unwrap(),
            j!([
                {"id": "a", "total": 129.5, "paid": false, "tags": [1]},
                {"id": "b", "total": 12, "paid": true, "tags": null},
                {"id": "c", "total": null, "paid": false, "tags": "x"},
            ])
        );
    }

    #[test]
    fn a_hostile_value_is_only_a_value() {
        let db = orders();
        let evil = "a'; drop table orders; --";
        let found = sql(&db, "select id from orders where id = :id", record([("id", text(evil))])).unwrap();
        assert_eq!(found, j!([]));
        insert(&mut TestHost::new(), &[db.clone(), text("orders"), record([("id", text(evil))])]).unwrap();
        assert_eq!(count(&mut TestHost::new(), &[db.clone(), text("orders")]).unwrap().as_num().unwrap(), 4.0);
        let table = text("orders\" (id) values ('x'); drop table orders; --");
        assert!(insert(&mut TestHost::new(), &[db.clone(), table, record([("id", text("x"))])]).is_err());
        assert!(sql(&db, "select 1; drop table orders", none()).is_err());
        assert_eq!(count(&mut TestHost::new(), &[db, text("orders")]).unwrap().as_num().unwrap(), 4.0);
    }

    #[test]
    fn parameters_have_to_match_the_statement() {
        let db = orders();
        let why = |s: &str, p: Value| sql(&db, s, p).unwrap_err().message;
        let id = || record([("id", text("a"))]);
        assert_eq!(why("select 1", id()), "this statement has no parameter id");
        assert_eq!(why("select :other", id()), "missing parameter other");
        assert_eq!(why("select ?", id()), "this statement has a parameter with no name");
        assert_eq!(why("select * from nope", none()), "no such table: nope in: select * from nope");
        assert_eq!(why("select x'00' as b", none()), "b holds a blob, which monty has no type for");
        assert!(why("select 9007199254740993 as n", none()).contains("exactly"));
    }

    #[test]
    fn a_count_is_of_the_rows_this_statement_changed() {
        let db = orders();
        assert_eq!(exec(&db, "update orders set paid = 1"), 3.0);
        assert_eq!(exec(&db, "create table t (id integer)"), 0.0);
        assert_eq!(exec(&db, "delete from orders where id = 'zz'"), 0.0);
    }

    #[test]
    fn a_failed_transaction_leaves_nothing_behind() {
        let db = orders();
        let inner = db.clone();
        let mut host = TestHost::calling(move |_, _| {
            exec(&inner, "delete from orders");
            fail("stop")
        });
        assert_eq!(transaction(&mut host, &[db.clone(), none()]).err().unwrap().message, "stop");
        assert_eq!(sql(&db, "select id from orders", none()).unwrap().as_array().unwrap().len(), 3);

        let twice = record([("id", text("z"))]);
        exec(&db, "create unique index u on orders (id)");
        assert!(insert_all(&mut TestHost::new(), &[db.clone(), text("orders"), Value::list(vec![twice.clone(), twice])]).is_err());
        assert_eq!(sql(&db, "select id from orders", none()).unwrap().as_array().unwrap().len(), 3);
    }

    #[test]
    fn an_inner_transaction_undoes_only_itself() {
        let db = orders();
        let handle = db.downcast::<Db>().unwrap();
        atomically(handle, || {
            exec(&db, "delete from orders where id = 'a'");
            let _ = atomically(handle, || {
                exec(&db, "delete from orders");
                fail::<()>("inner")
            });
            Ok(())
        })
        .unwrap();
        assert_eq!(sql(&db, "select id from orders", none()).unwrap(), j!([{"id": "b"}, {"id": "c"}]));
    }

    #[test]
    fn a_cursor_outlives_the_handle_it_came_from() {
        let host = &mut TestHost::new();
        let db = orders();
        let rows = cursor(host, &[db.clone(), text("select id from orders"), none()]).unwrap();
        assert_eq!(as_json(&next(host, &[rows.clone()]).unwrap()), j!({"id": "a"}));
        close(host, &[db.clone()]).unwrap();
        drop(db);
        next(host, &[rows.clone()]).unwrap();
        next(host, &[rows.clone()]).unwrap();
        assert!(matches!(next(host, &[rows.clone()]).unwrap(), Value::Missing));
        assert!(matches!(next(host, &[rows]).unwrap(), Value::Missing));
    }

    #[test]
    fn a_database_in_memory_cannot_reach_a_file() {
        let path = std::env::temp_dir().join(format!("monty-memory-{}.db", std::process::id()));
        for how in ["attach '{}' as other", "vacuum into '{}'"] {
            let statement = how.replace("{}", &path.display().to_string());
            assert!(script(&mut TestHost::new(), &[orders(), text(&statement)]).is_err(), "{how}");
            assert!(!path.exists(), "{how}");
        }
    }

    #[test]
    fn a_closed_database_is_refused() {
        let db = fresh();
        close(&mut TestHost::new(), &[db.clone()]).unwrap();
        assert_eq!(sql(&db, "select 1", none()).unwrap_err().message, "this database is closed");
    }

    #[test]
    fn migrations_run_once_in_order_and_a_broken_one_leaves_no_trace() {
        let db = fresh();
        let step = |v: f64, up: &str| record([("up", text(up)), ("version", Value::Num(v))]);
        let go = |steps: Vec<Value>| migrate(&mut TestHost::new(), &[db.clone(), Value::list(steps)]);
        let two = step(2.0, "alter table t add column label text");
        let one = step(1.0, "create table t (id integer); create index i on t (id)");
        assert_eq!(go(vec![two.clone(), one.clone()]).unwrap().as_num().unwrap(), 2.0);
        assert_eq!(go(vec![one.clone(), two]).unwrap().as_num().unwrap(), 0.0);
        let bad = step(3.0, "create table u (id integer); create table t (id integer)");
        assert!(go(vec![bad]).err().unwrap().message.starts_with("migration 3: table t already exists"));
        assert!(sql(&db, "select * from u", none()).is_err());
        assert!(go(vec![one.clone(), one]).is_err());
        let found = schema(&mut TestHost::new(), &[db, text("t")]).unwrap();
        assert_eq!(as_json(&found)[1], j!({"name": "label", "required": false, "type": "text"}));
    }
}
