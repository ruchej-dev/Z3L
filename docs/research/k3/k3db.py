#!/usr/bin/env python3
"""Read-only probe for a foreign MSSQL database: the prior art, never our code.

Purpose: study the *structure* of a K3-Mebel nomenclature base -- schemas,
tables, columns, keys, row counts, a few sample rows -- so the domain can be
understood and written down in our own words. Nothing here is built, imported
or run by Z3L: `docs/research/k3/NOMENCLATURE_DB.md` is the runbook, this is
the tool it drives, and `AGENTS.md` §4.6 rules on what may leave it.

Nothing is ever written to the server: every statement runs inside
SET TRANSACTION ISOLATION LEVEL READ UNCOMMITTED, and a statement naming
insert/update/delete/merge/drop/alter/create/truncate/exec is refused before
it is sent. Read-only by construction, not by discipline.

Connection comes from the environment so no password lands on disk:
  K3DB_HOST  K3DB_PORT (default 1433)  K3DB_USER  K3DB_PASSWORD  K3DB_NAME
  K3DB_TDS   optional TDS version for a server that needs one (7.3, 7.4)

Examples (see the runbook for the container the base is attached to):
  python3 k3db.py info
  python3 k3db.py find номен
  python3 k3db.py tables --like '%номен%'
  python3 k3db.py ddl NPropertyValues
  python3 k3db.py keys NPropertyValues
  python3 k3db.py sample NNomenclature -n 5 --where "MatKindID = 36"
  python3 k3db.py --tsv /tmp/props.tsv sql "SELECT * FROM NProperties"

Connection and output options are global, so they come before the verb:
  python3 k3db.py --limit 500 sql "…"   (wrong: k3db.py sql "…" --limit 500)
"""

import argparse
import os
import re
import sys

import pymssql

READ_ONLY_PREFIX = "SET TRANSACTION ISOLATION LEVEL READ UNCOMMITTED;\n"


def connect(args):
    host = args.host or os.environ.get("K3DB_HOST")
    user = args.user or os.environ.get("K3DB_USER")
    password = args.password or os.environ.get("K3DB_PASSWORD")
    database = args.db or os.environ.get("K3DB_NAME")
    port = int(args.port or os.environ.get("K3DB_PORT") or 1433)
    if not host or not user:
        sys.exit(
            "missing connection: set K3DB_HOST / K3DB_USER / K3DB_PASSWORD / K3DB_NAME "
            "or pass --host/--user/--password/--db"
        )
    kwargs = dict(server=host, port=port, user=user, password=password,
                  database=database, login_timeout=15, timeout=120,
                  charset="UTF-8", autocommit=True)
    tds = os.environ.get("K3DB_TDS") or args.tds
    if tds:
        kwargs["tds_version"] = tds
    try:
        return pymssql.connect(**kwargs)
    except Exception as exc:  # noqa: BLE001 - report, do not traceback over the owner
        sys.exit(f"connection failed: {type(exc).__name__}: {exc}")


def query(conn, sql, params=None):
    cur = conn.cursor()
    cur.execute(READ_ONLY_PREFIX + sql, params or ())
    cols = [d[0] for d in cur.description] if cur.description else []
    rows = cur.fetchall()
    return cols, rows


def render(cols, rows, limit=200, tsv=None):
    if tsv:
        with open(tsv, "w", encoding="utf-8") as fh:
            fh.write("\t".join(cols) + "\n")
            for r in rows:
                fh.write("\t".join("" if v is None else str(v).replace("\t", " ") for v in r) + "\n")
        print(f"{len(rows)} rows -> {tsv}")
        return
    if not cols:
        print("(no result set)")
        return
    out = [[("" if v is None else str(v)) for v in r] for r in rows[:limit]]
    widths = [len(c) for c in cols]
    for r in out:
        for i, v in enumerate(r):
            if len(v) > 120:
                v = r[i] = v[:117] + "..."
            widths[i] = max(widths[i], len(v))
    line = "  ".join(c.ljust(w) for c, w in zip(cols, widths))
    print(line)
    print("-" * min(len(line), 240))
    for r in out:
        print("  ".join(v.ljust(w) for v, w in zip(r, widths)))
    if len(rows) > limit:
        print(f"... {len(rows) - limit} more rows (use --limit)")
    else:
        print(f"({len(rows)} rows)")


# --- system catalog queries -------------------------------------------------

def cmd_info(conn, args):
    cols, rows = query(conn, """
        SELECT
            @@SERVERNAME              AS server_name,
            DB_NAME()                 AS db_name,
            CAST(SERVERPROPERTY('ProductVersion') AS nvarchar(64)) AS product_version,
            CAST(SERVERPROPERTY('ProductLevel')   AS nvarchar(64)) AS product_level,
            CAST(SERVERPROPERTY('Edition')        AS nvarchar(128)) AS edition,
            CAST(DATABASEPROPERTYEX(DB_NAME(),'Collation') AS nvarchar(128)) AS collation""")
    render(cols, rows, 400, args.tsv)
    print()
    cols, rows = query(conn, """
        SELECT s.name AS schema_name,
               COUNT(DISTINCT t.object_id) AS tables,
               SUM(CASE WHEN t.type = 'U' THEN 1 ELSE 0 END) AS user_tables
        FROM sys.schemas s
        LEFT JOIN sys.tables t ON t.schema_id = s.schema_id
        GROUP BY s.name
        ORDER BY COUNT(DISTINCT t.object_id) DESC, s.name""")
    render(cols, rows, limit=args.limit, tsv=args.tsv)


def cmd_tables(conn, args):
    like = args.like
    where, params = "", []
    if like:
        where = "WHERE (s.name + '.' + t.name) LIKE %s"
        params = [like.replace("*", "%")]
    cols, rows = query(conn, f"""
        SELECT s.name AS schema_name, t.name AS table_name, t.type_desc,
               p.rows AS approx_rows,
               (SELECT COUNT(*) FROM sys.columns c WHERE c.object_id = t.object_id) AS cols,
               CAST(ep.value AS nvarchar(200)) AS description
        FROM sys.tables t
        JOIN sys.schemas s ON s.schema_id = t.schema_id
        LEFT JOIN (SELECT object_id, SUM(rows) AS rows FROM sys.partitions
                   WHERE index_id IN (0,1) GROUP BY object_id) p ON p.object_id = t.object_id
        LEFT JOIN sys.extended_properties ep
               ON ep.major_id = t.object_id AND ep.minor_id = 0 AND ep.name = 'MS_Description'
        {where}
        ORDER BY s.name, t.name""", params)
    render(cols, rows, limit=args.limit, tsv=args.tsv)


def cmd_columns(conn, args):
    pat = args.table.replace("*", "%")
    if "." not in args.table:
        pat = "%." + pat
    cols, rows = query(conn, """
        SELECT s.name AS schema_name, t.name AS table_name, c.column_id,
               c.name AS column_name, ty.name AS type_name, c.max_length,
               c.precision, c.scale, c.is_nullable, c.is_identity,
               CAST(dc.definition AS nvarchar(200)) AS default_def,
               CAST(ep.value AS nvarchar(400)) AS description
        FROM sys.columns c
        JOIN sys.tables t ON t.object_id = c.object_id
        JOIN sys.schemas s ON s.schema_id = t.schema_id
        JOIN sys.types ty ON ty.user_type_id = c.user_type_id
        LEFT JOIN sys.default_constraints dc ON dc.object_id = c.default_object_id
        LEFT JOIN sys.extended_properties ep
               ON ep.major_id = c.object_id AND ep.minor_id = c.column_id
              AND ep.name = 'MS_Description'
        WHERE (s.name + '.' + t.name) LIKE %s
        ORDER BY s.name, t.name, c.column_id""", (pat,))
    render(cols, rows, limit=args.limit, tsv=args.tsv)


def cmd_find(conn, args):
    """Search tables and columns by name -- the fastest way into an unknown base."""
    pat = "%" + args.word.replace("*", "%") + "%"
    cols, rows = query(conn, """
        SELECT 'TABLE' AS kind, s.name + '.' + t.name AS where_, '' AS column_name, '' AS type_name
        FROM sys.tables t JOIN sys.schemas s ON s.schema_id = t.schema_id
        WHERE t.name LIKE %s OR s.name LIKE %s
        UNION ALL
        SELECT 'COLUMN', s.name + '.' + t.name, c.name, ty.name
        FROM sys.columns c
        JOIN sys.tables t ON t.object_id = c.object_id
        JOIN sys.schemas s ON s.schema_id = t.schema_id
        JOIN sys.types ty ON ty.user_type_id = c.user_type_id
        WHERE c.name LIKE %s
        ORDER BY kind, where_""", (pat, pat, pat))
    render(cols, rows, limit=args.limit, tsv=args.tsv)


def cmd_keys(conn, args):
    pat = args.table.replace("*", "%")
    if "." not in args.table:
        pat = "%." + pat
    cols, rows = query(conn, """
        SELECT s.name + '.' + t.name AS table_name, i.name AS key_name,
               i.type_desc, i.is_unique, i.is_primary_key,
               STUFF((SELECT ',' + c.name
                      FROM sys.index_columns ic
                      JOIN sys.columns c ON c.object_id = ic.object_id AND c.column_id = ic.column_id
                      WHERE ic.object_id = i.object_id AND ic.index_id = i.index_id
                      ORDER BY ic.key_ordinal
                      FOR XML PATH('')), 1, 1, '') AS columns
        FROM sys.indexes i
        JOIN sys.tables t ON t.object_id = i.object_id
        JOIN sys.schemas s ON s.schema_id = t.schema_id
        WHERE (s.name + '.' + t.name) LIKE %s AND i.name IS NOT NULL
        ORDER BY s.name, t.name, i.index_id""", (pat,))
    render(cols, rows, limit=args.limit, tsv=args.tsv)

    cols, rows = query(conn, """
        SELECT fk.name AS fk_name,
               OBJECT_SCHEMA_NAME(fk.parent_object_id) + '.' + OBJECT_NAME(fk.parent_object_id) AS child,
               STUFF((SELECT ',' + c.name FROM sys.foreign_key_columns fkc
                      JOIN sys.columns c ON c.object_id = fkc.parent_object_id
                                        AND c.column_id = fkc.parent_column_id
                      WHERE fkc.constraint_object_id = fk.object_id
                      ORDER BY fkc.constraint_column_id FOR XML PATH('')), 1, 1, '') AS child_cols,
               OBJECT_SCHEMA_NAME(fk.referenced_object_id) + '.' + OBJECT_NAME(fk.referenced_object_id) AS parent,
               STUFF((SELECT ',' + c.name FROM sys.foreign_key_columns fkc
                      JOIN sys.columns c ON c.object_id = fkc.referenced_object_id
                                        AND c.column_id = fkc.referenced_column_id
                      WHERE fkc.constraint_object_id = fk.object_id
                      ORDER BY fkc.constraint_column_id FOR XML PATH('')), 1, 1, '') AS parent_cols
        FROM sys.foreign_keys fk
        WHERE (OBJECT_SCHEMA_NAME(fk.parent_object_id) + '.' + OBJECT_NAME(fk.parent_object_id)) LIKE %s
           OR (OBJECT_SCHEMA_NAME(fk.referenced_object_id) + '.' + OBJECT_NAME(fk.referenced_object_id)) LIKE %s
        ORDER BY child""", (pat, pat))
    render(cols, rows, limit=args.limit, tsv=args.tsv)


def cmd_ddl(conn, args):
    """Synthesize a CREATE TABLE from the catalog -- enough to read the layout."""
    parts = args.table.split(".", 1)
    schema = parts[0] if len(parts) == 2 else "dbo"
    table = parts[1] if len(parts) == 2 else parts[0]
    cols, rows = query(conn, """
        SELECT c.name, ty.name AS type_name, c.max_length, c.precision, c.scale,
               c.is_nullable, c.is_identity, CAST(dc.definition AS nvarchar(200)) AS default_def
        FROM sys.columns c
        JOIN sys.tables t ON t.object_id = c.object_id
        JOIN sys.schemas s ON s.schema_id = t.schema_id
        JOIN sys.types ty ON ty.user_type_id = c.user_type_id
        LEFT JOIN sys.default_constraints dc ON dc.object_id = c.default_object_id
        WHERE s.name = %s AND t.name = %s
        ORDER BY c.column_id""", (schema, table))
    if not rows:
        sys.exit(f"no such table: {schema}.{table}")
    print(f"CREATE TABLE [{schema}].[{table}] (")
    widths = {c: max(len(str(r[i] or "")) for r in rows) for i, c in enumerate(cols)}
    for r in rows:
        d = dict(zip(cols, r))
        t = d["type_name"]
        if t in ("varchar", "char", "varbinary", "binary"):
            t = f"{t}({'max' if d['max_length'] == -1 else d['max_length']})"
        elif t in ("nvarchar", "nchar"):
            t = f"{t}({'max' if d['max_length'] == -1 else d['max_length'] // 2})"
        elif t in ("decimal", "numeric"):
            t = f"{t}({d['precision']},{d['scale']})"
        bits = [f"  [{d['name']}]".ljust(widths["name"] + 5), t.ljust(widths["type_name"] + 3)]
        if d["is_identity"]:
            bits.append("IDENTITY")
        bits.append("NULL" if d["is_nullable"] else "NOT NULL")
        if d["default_def"]:
            bits.append(f"DEFAULT {d['default_def']}")
        print(" ".join(bits).rstrip() + ",")
    print(");")


def cmd_sample(conn, args):
    parts = args.table.split(".", 1)
    schema = parts[0] if len(parts) == 2 else "dbo"
    table = parts[1] if len(parts) == 2 else parts[0]
    if not re.fullmatch(r"[\w ]+", schema + table):
        sys.exit("bad table name")
    if args.where:
        sql = f"SELECT TOP {int(args.n)} * FROM [{schema}].[{table}] WHERE {args.where}"
    else:
        sql = f"SELECT TOP {int(args.n)} * FROM [{schema}].[{table}]"
    cols, rows = query(conn, sql)
    render(cols, rows, limit=args.limit, tsv=args.tsv)


def cmd_sql(conn, args):
    sql = args.sql if args.sql else sys.stdin.read()
    if re.search(r"\b(insert|update|delete|merge|drop|alter|create|truncate|exec)\b", sql, re.I):
        sys.exit("refusing: this probe is read-only")
    cols, rows = query(conn, sql)
    render(cols, rows, limit=args.limit, tsv=args.tsv)


def main():
    p = argparse.ArgumentParser(description="read-only MSSQL probe")
    p.add_argument("--host"); p.add_argument("--port"); p.add_argument("--user")
    p.add_argument("--password"); p.add_argument("--db"); p.add_argument("--tds")
    p.add_argument("--limit", type=int, default=400)
    p.add_argument("--tsv", help="write the result as TSV to this file instead of the console")
    sub = p.add_subparsers(dest="cmd", required=True)

    sub.add_parser("info")

    t = sub.add_parser("tables"); t.add_argument("--like")

    c = sub.add_parser("columns"); c.add_argument("table")

    f = sub.add_parser("find"); f.add_argument("word")

    k = sub.add_parser("keys"); k.add_argument("table", nargs="?", default="%")

    d = sub.add_parser("ddl"); d.add_argument("table")

    s = sub.add_parser("sample"); s.add_argument("table")
    s.add_argument("-n", type=int, default=20); s.add_argument("--where")

    q = sub.add_parser("sql"); q.add_argument("sql", nargs="?")

    args = p.parse_args()
    conn = connect(args)
    handlers = {"info": cmd_info, "tables": cmd_tables, "columns": cmd_columns,
                "find": cmd_find, "keys": cmd_keys, "ddl": cmd_ddl,
                "sample": cmd_sample, "sql": cmd_sql}
    try:
        handlers[args.cmd](conn, args)
    except pymssql.Error as exc:
        sys.exit(f"query failed: {exc}")
    finally:
        conn.close()


if __name__ == "__main__":
    main()
