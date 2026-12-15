//! Integration tests for dsql-lint.
//!
//! Matrix-driven test groups:
//!   1. Supported types — every DSQL type must lint clean
//!   2. Error detection — every unsupported pattern must be caught
//!   3. Suggestion validity — every suggested replacement must itself be valid
//!   4. False positives — valid SQL must not trigger errors
//!   5. Additional error detection
//!   6. Fixtures — realistic multi-statement SQL files

mod common;

use dsql_lint::{fix_sql, lint_sql, LintRule};
use strum::IntoEnumIterator;

// ═══════════════════════════════════════════════════════════════════════
// 1. SUPPORTED TYPES MATRIX
// ═══════════════════════════════════════════════════════════════════════
// Shared list lives in tests/common/mod.rs. If a new lint rule
// false-positives on a valid type, this catches it.

#[test]
fn supported_types_produce_zero_errors() {
    for (label, col_type) in common::SUPPORTED_TYPES {
        let sql = format!("CREATE TABLE _type_test (col {col_type});");
        let diags = lint_sql(&sql);
        assert!(
            diags.is_empty(),
            "[{label}] Supported type `{col_type}` triggered errors:\n  SQL: {sql}\n  Errors: {diags:?}"
        );
    }
}

#[test]
fn supported_foreign_key_forms_produce_zero_errors() {
    let cases = [
        "CREATE TABLE child (parent_id INT REFERENCES parent);",
        "CREATE TABLE child (parent_id INT REFERENCES parent(id) ON DELETE CASCADE ON UPDATE SET NULL DEFERRABLE INITIALLY DEFERRED);",
        "CREATE TABLE child (parent_id INT DEFAULT 1 REFERENCES parent(id) ON DELETE SET DEFAULT ON UPDATE RESTRICT);",
        "CREATE TABLE child (a INT, b INT, FOREIGN KEY (a, b) REFERENCES parent(a, b) MATCH FULL);",
        "CREATE TABLE node (id INT PRIMARY KEY, parent_id INT REFERENCES node(id));",
        "ALTER TABLE child ADD CONSTRAINT child_parent_fkey FOREIGN KEY (parent_id) REFERENCES parent(id) NOT VALID;",
        "ALTER TABLE child ALTER CONSTRAINT child_parent_fkey DEFERRABLE INITIALLY IMMEDIATE;",
        "ALTER TABLE child ALTER CONSTRAINT child_parent_fkey NOT DEFERRABLE;",
        "ALTER TABLE child DROP CONSTRAINT child_parent_fkey;",
        "SET CONSTRAINTS ALL DEFERRED;",
        "SET CONSTRAINTS child_parent_fkey IMMEDIATE;",
    ];

    for sql in cases {
        let diags = lint_sql(sql);
        assert!(
            diags.is_empty(),
            "Supported foreign key SQL triggered errors:\n  SQL: {sql}\n  Errors: {diags:?}"
        );
    }
}

// ═══════════════════════════════════════════════════════════════════════
// 2. ERROR DETECTION MATRIX
// ═══════════════════════════════════════════════════════════════════════
// Every unsupported pattern the linter should catch, tested through the
// full lint_sql pipeline (statement splitting + parsing + all rules).
// (category, sql, expected message substring)

const ERROR_CASES: &[(&str, &str, &str)] = &[
    // SERIAL variants — all aliases
    (
        "serial",
        "CREATE TABLE t (id SERIAL PRIMARY KEY);",
        "SERIAL",
    ),
    (
        "serial",
        "CREATE TABLE t (id SERIAL4 PRIMARY KEY);",
        "SERIAL4",
    ),
    (
        "serial",
        "CREATE TABLE t (id BIGSERIAL PRIMARY KEY);",
        "BIGSERIAL",
    ),
    (
        "serial",
        "CREATE TABLE t (id SERIAL8 PRIMARY KEY);",
        "SERIAL8",
    ),
    (
        "serial",
        "CREATE TABLE t (id SMALLSERIAL PRIMARY KEY);",
        "SMALLSERIAL",
    ),
    (
        "serial",
        "CREATE TABLE t (id SERIAL2 PRIMARY KEY);",
        "SERIAL2",
    ),
    // Unsupported foreign key forms
    (
        "fk-match",
        "CREATE TABLE t (id INT, cid INT, FOREIGN KEY (cid) REFERENCES c(id) MATCH PARTIAL);",
        "MATCH PARTIAL",
    ),
    (
        "fk-enforced",
        "CREATE TABLE t (id INT, cid INT, FOREIGN KEY (cid) REFERENCES c(id) ENFORCED);",
        "ENFORCED",
    ),
    (
        "fk-not-enforced",
        "CREATE TABLE t (id INT, cid INT REFERENCES c(id) NOT ENFORCED);",
        "NOT ENFORCED",
    ),
    // Temp tables
    ("temp", "CREATE TEMP TABLE t (id INT);", "TEMPORARY"),
    ("temp", "CREATE TEMPORARY TABLE t (id INT);", "TEMPORARY"),
    // Array types
    ("array", "CREATE TABLE t (id INT, tags TEXT[]);", "array"),
    ("array", "CREATE TABLE t (id INT, scores INT[]);", "array"),
    // Partition
    (
        "partition",
        "CREATE TABLE t (id INT, d DATE) PARTITION BY RANGE (d);",
        "PARTITION",
    ),
    // Truncate
    ("truncate", "TRUNCATE TABLE orders;", "TRUNCATE"),
    // Trigger
    (
        "trigger",
        "CREATE TRIGGER trg AFTER INSERT ON t FOR EACH ROW EXECUTE FUNCTION f();",
        "TRIGGER",
    ),
    // Extension
    (
        "extension",
        "CREATE EXTENSION IF NOT EXISTS pgcrypto;",
        "EXTENSION",
    ),
    // Index without ASYNC
    ("index", "CREATE INDEX idx_foo ON t(col);", "ASYNC"),
    ("index", "CREATE UNIQUE INDEX idx_bar ON t(col);", "ASYNC"),
    (
        "index-using-btree",
        "CREATE INDEX ASYNC idx ON t USING btree(col);",
        "USING",
    ),
    (
        "index-using-gin",
        "CREATE INDEX ASYNC idx ON t USING gin(col);",
        "USING",
    ),
    (
        "index-using-hash",
        "CREATE INDEX ASYNC idx ON t USING hash(col);",
        "USING",
    ),
    (
        "index-using-btree-after-cols",
        "CREATE INDEX ASYNC idx ON t(col) USING btree;",
        "USING",
    ),
    (
        "index-using-hash-after-cols",
        "CREATE INDEX ASYNC idx ON t(col) USING hash;",
        "USING",
    ),
    (
        "index-using-no-async",
        "CREATE INDEX idx ON t(col) USING btree;",
        "USING",
    ),
    (
        "index-concurrently",
        "CREATE INDEX CONCURRENTLY idx ON t(col);",
        "CONCURRENTLY",
    ),
    (
        "index-volatile-partial-predicate",
        "CREATE INDEX ASYNC idx ON t(col) WHERE random() > 0.5;",
        "random",
    ),
    // ALTER TABLE
    (
        "alter-serial",
        "ALTER TABLE t ADD COLUMN id SERIAL;",
        "SERIAL",
    ),
    (
        "alter-array",
        "ALTER TABLE t ADD COLUMN tags TEXT[];",
        "array",
    ),
    (
        "alter-fk-column",
        "ALTER TABLE t ADD COLUMN cid INT REFERENCES c(id);",
        "ADD COLUMN",
    ),
    (
        "alter-fk-constraint",
        "ALTER TABLE t ADD CONSTRAINT fk_c FOREIGN KEY (cid) REFERENCES c(id);",
        "NOT VALID",
    ),
    // INHERITS clause
    (
        "inherits",
        "CREATE TABLE child (extra INT) INHERITS (parent);",
        "INHERITS",
    ),
    // CREATE TABLE AS
    (
        "create-table-as",
        "CREATE TABLE t AS SELECT 1 AS id;",
        "CREATE TABLE AS",
    ),
    // TABLESPACE on table
    (
        "tablespace-table",
        "CREATE TABLE t (id INT) TABLESPACE my_space;",
        "TABLESPACE",
    ),
    // Temporary view
    (
        "temp-view",
        "CREATE TEMPORARY VIEW v AS SELECT 1;",
        "TEMPORARY VIEW",
    ),
    // Materialized view
    (
        "mat-view",
        "CREATE MATERIALIZED VIEW mv AS SELECT 1;",
        "MATERIALIZED VIEW",
    ),
    // CREATE DATABASE
    (
        "create-database",
        "CREATE DATABASE mydb;",
        "CREATE DATABASE",
    ),
    // CREATE POLICY
    (
        "create-policy",
        "CREATE POLICY p ON t USING (true);",
        "CREATE POLICY",
    ),
    // SAVEPOINT
    ("savepoint", "SAVEPOINT sp1;", "SAVEPOINT"),
    // RELEASE SAVEPOINT
    (
        "release-savepoint",
        "RELEASE SAVEPOINT sp1;",
        "RELEASE SAVEPOINT",
    ),
    // ROLLBACK TO SAVEPOINT
    (
        "rollback-to-savepoint",
        "ROLLBACK TO SAVEPOINT sp1;",
        "ROLLBACK TO SAVEPOINT",
    ),
    // DECLARE CURSOR
    ("declare-cursor", "DECLARE c CURSOR FOR SELECT 1;", "CURSOR"),
    // CREATE TYPE
    (
        "create-type",
        "CREATE TYPE mood AS ENUM ('happy', 'sad');",
        "CREATE TYPE",
    ),
    // CREATE SERVER
    (
        "create-server",
        "CREATE SERVER s FOREIGN DATA WRAPPER w;",
        "CREATE SERVER",
    ),
    (
        "lock-table",
        "LOCK TABLE t IN ACCESS EXCLUSIVE MODE;",
        "LOCK TABLE",
    ),
    // VACUUM
    ("vacuum", "VACUUM;", "VACUUM"),
    ("vacuum-full", "VACUUM FULL t;", "VACUUM"),
    // ALTER INDEX
    (
        "alter-index",
        "ALTER INDEX idx_name RENAME TO idx_new;",
        "ALTER INDEX",
    ),
    // ALTER FUNCTION — only property-change Actions are rejected here.
    // OWNER TO / RENAME TO / SET SCHEMA are covered by FALSE_POSITIVE_CASES in common/mod.rs.
    (
        "alter-function-immutable",
        "ALTER FUNCTION fn() IMMUTABLE;",
        "ALTER FUNCTION",
    ),
    (
        "alter-function-strict",
        "ALTER FUNCTION fn() STRICT;",
        "ALTER FUNCTION",
    ),
    // ALTER AGGREGATE — entire family rejected
    (
        "alter-aggregate-rename",
        "ALTER AGGREGATE my_agg(integer) RENAME TO new_agg;",
        "ALTER AGGREGATE",
    ),
    (
        "alter-aggregate-owner",
        "ALTER AGGREGATE my_agg(*) OWNER TO admin;",
        "ALTER AGGREGATE",
    ),
    // ALTER POLICY
    (
        "alter-policy",
        "ALTER POLICY p ON t USING (true);",
        "ALTER POLICY",
    ),
    // ALTER TYPE
    (
        "alter-type-add-value",
        "ALTER TYPE mood ADD VALUE 'neutral';",
        "ALTER TYPE",
    ),
    (
        "alter-type-rename",
        "ALTER TYPE mood RENAME TO feeling;",
        "ALTER TYPE",
    ),
    // ALTER ROLE — WithOptions and Set are rejected
    (
        "alter-role-password",
        "ALTER ROLE r WITH PASSWORD 'pw';",
        "PASSWORD",
    ),
    (
        "alter-role-valid-until",
        "ALTER ROLE r VALID UNTIL 'infinity';",
        "VALID UNTIL",
    ),
    (
        "alter-role-superuser",
        "ALTER ROLE r SUPERUSER;",
        "SUPERUSER",
    ),
    (
        "alter-role-createrole",
        "ALTER ROLE r CREATEROLE;",
        "CREATEROLE",
    ),
    (
        "alter-role-multi-option",
        "ALTER ROLE r WITH PASSWORD 'pw' VALID UNTIL 'infinity' SUPERUSER;",
        "PASSWORD, VALID UNTIL, SUPERUSER",
    ),
    (
        "alter-role-set",
        "ALTER ROLE r SET work_mem = '64MB';",
        "ALTER ROLE",
    ),
    // ALTER USER — blanket-rejected (alias of ALTER ROLE in PostgreSQL).
    (
        "alter-user-password",
        "ALTER USER u WITH PASSWORD 'pw';",
        "ALTER USER",
    ),
    // DROP MATERIALIZED VIEW / TYPE / TRIGGER / POLICY
    (
        "drop-materialized-view",
        "DROP MATERIALIZED VIEW mv;",
        "MATERIALIZED VIEW 'mv'",
    ),
    ("drop-type", "DROP TYPE mood;", "DROP TYPE 'mood'"),
    ("drop-trigger", "DROP TRIGGER trg ON t;", "DROP TRIGGER"),
    ("drop-policy", "DROP POLICY p ON t;", "DROP POLICY"),
    // Identity column with non-BIGINT type
    (
        "identity-non-bigint",
        "CREATE TABLE t (id INTEGER GENERATED ALWAYS AS IDENTITY);",
        "Identity column",
    ),
    (
        "identity-non-bigint-small",
        "CREATE TABLE t (id SMALLINT GENERATED BY DEFAULT AS IDENTITY);",
        "Identity column",
    ),
    // CREATE SEQUENCE — non-BIGINT type
    (
        "seq-non-bigint",
        "CREATE SEQUENCE s AS INTEGER;",
        "CREATE SEQUENCE with type",
    ),
    // CREATE SEQUENCE — invalid CACHE value
    (
        "seq-bad-cache",
        "CREATE SEQUENCE s CACHE 100;",
        "CACHE value",
    ),
    (
        "seq-bad-cache-2",
        "CREATE SEQUENCE s CACHE 2;",
        "CACHE value",
    ),
    // CACHE boundary: 65535 should be an error (must be 1 or >= 65536)
    (
        "seq-bad-cache-boundary",
        "CREATE SEQUENCE s CACHE 65535;",
        "CACHE value",
    ),
    // CACHE negative value
    (
        "seq-bad-cache-negative",
        "CREATE SEQUENCE s CACHE -1;",
        "CACHE value",
    ),
    // CACHE 0
    (
        "seq-bad-cache-zero",
        "CREATE SEQUENCE s CACHE 0;",
        "CACHE value",
    ),
    // Identity column with invalid CACHE value (type is fine, CACHE is not)
    (
        "identity-bad-cache",
        "CREATE TABLE t (id BIGINT GENERATED ALWAYS AS IDENTITY (CACHE 100));",
        "CACHE value",
    ),
    // ALTER TABLE — Row-Level Security
    (
        "alter-enable-rls",
        "ALTER TABLE t ENABLE ROW LEVEL SECURITY;",
        "ROW LEVEL SECURITY",
    ),
    (
        "alter-disable-rls",
        "ALTER TABLE t DISABLE ROW LEVEL SECURITY;",
        "ROW LEVEL SECURITY",
    ),
    (
        "alter-force-rls",
        "ALTER TABLE t FORCE ROW LEVEL SECURITY;",
        "ROW LEVEL SECURITY",
    ),
    (
        "alter-noforce-rls",
        "ALTER TABLE t NO FORCE ROW LEVEL SECURITY;",
        "ROW LEVEL SECURITY",
    ),
    // ALTER TABLE — Replica Identity
    (
        "alter-replica-identity",
        "ALTER TABLE t REPLICA IDENTITY FULL;",
        "REPLICA IDENTITY",
    ),
    // ALTER TABLE — VALIDATE CONSTRAINT
    (
        "alter-validate-constraint",
        "ALTER TABLE t VALIDATE CONSTRAINT c1;",
        "VALIDATE CONSTRAINT",
    ),
    // ENABLE/DISABLE RULE
    (
        "enable-rule",
        "ALTER TABLE t ENABLE RULE r1;",
        "ENABLE RULE",
    ),
    (
        "disable-rule",
        "ALTER TABLE t DISABLE RULE r1;",
        "DISABLE RULE",
    ),
    (
        "enable-always-rule",
        "ALTER TABLE t ENABLE ALWAYS RULE r1;",
        "ENABLE ALWAYS RULE",
    ),
    (
        "enable-replica-rule",
        "ALTER TABLE t ENABLE REPLICA RULE r1;",
        "ENABLE REPLICA RULE",
    ),
    (
        "pk-using-index",
        "ALTER TABLE t ADD PRIMARY KEY USING INDEX my_idx;",
        "PRIMARY KEY USING INDEX",
    ),
    // COPY
    // COPY with server-side file path
    (
        "copy-from-file",
        "COPY t FROM '/tmp/data.csv';",
        "STDIN/STDOUT",
    ),
    ("copy-to-file", "COPY t TO '/tmp/data.csv';", "STDIN/STDOUT"),
    // COPY with PROGRAM
    (
        "copy-from-program",
        "COPY t FROM PROGRAM 'cat /tmp/data.csv';",
        "STDIN/STDOUT",
    ),
];

#[test]
fn error_detection_matrix() {
    for (category, sql, expected) in ERROR_CASES {
        let diags = lint_sql(sql);
        assert!(
            diags.iter().any(|d| d.message.contains(expected)),
            "[{category}] Expected error containing {expected:?} for:\n  {sql}\n  got: {diags:?}"
        );
    }
}

// ═══════════════════════════════════════════════════════════════════════
// 3. SUGGESTION VALIDITY MATRIX
// ═══════════════════════════════════════════════════════════════════════
// Every SQL replacement the linter suggests must itself be valid DSQL.
// Column-type suggestions are wrapped in CREATE TABLE; command suggestions
// are tested directly.

const SUGGESTED_COLUMN_TYPES: &[&str] = &["BIGINT GENERATED BY DEFAULT AS IDENTITY (CACHE 1)"];

#[test]
fn suggested_column_types_are_dsql_valid() {
    for col_type in SUGGESTED_COLUMN_TYPES {
        let sql = format!("CREATE TABLE _test (id {col_type} PRIMARY KEY);");
        let diags = lint_sql(&sql);
        assert!(
            diags.is_empty(),
            "Suggested type `{col_type}` triggers errors:\n  SQL: {sql}\n  Errors: {diags:?}"
        );
    }
}

#[test]
fn suggested_async_index_is_valid() {
    let sql = "CREATE INDEX ASYNC idx_test ON t(col);";
    let diags = lint_sql(sql);
    assert!(
        !diags.iter().any(|d| d.message.contains("not supported")),
        "CREATE INDEX ASYNC should be valid, got: {diags:?}"
    );
}

#[test]
fn partial_index_is_supported() {
    let sql = "CREATE INDEX ASYNC idx_test ON t(col) WHERE col > 0;";
    let diags = lint_sql(sql);
    assert!(
        diags.is_empty(),
        "Partial indexes should be valid, got: {diags:?}"
    );
}

#[test]
fn async_validate_constraint_is_valid() {
    // The ASYNC form is the correct DSQL syntax and must lint clean.
    let sql = "ALTER TABLE ASYNC t VALIDATE CONSTRAINT c1;";
    let diags = lint_sql(sql);
    assert!(
        !diags
            .iter()
            .any(|d| d.rule == LintRule::ValidateConstraintAsync),
        "ALTER TABLE ASYNC ... VALIDATE CONSTRAINT should be valid, got: {diags:?}"
    );
}

#[test]
fn check_constraint_two_phase_workflow_is_valid() {
    let sql = "\
ALTER TABLE t ADD CONSTRAINT ck_positive CHECK (value > 0) NOT VALID;
ALTER TABLE ASYNC t VALIDATE CONSTRAINT ck_positive;";
    let diags = lint_sql(sql);
    assert!(
        diags.is_empty(),
        "Two-phase CHECK constraint workflow should be valid, got: {diags:?}"
    );
}

#[test]
fn unique_using_index_is_valid() {
    let sql = "\
ALTER TABLE users
  ADD CONSTRAINT users_email_key
  UNIQUE USING INDEX users_email_unique_idx;";
    let diags = lint_sql(sql);
    assert!(
        diags.is_empty(),
        "UNIQUE USING INDEX should be valid, got: {diags:?}"
    );
}

// ═══════════════════════════════════════════════════════════════════════
// 4. FALSE-POSITIVE MATRIX
// ═══════════════════════════════════════════════════════════════════════
// Valid SQL that must NOT trigger any errors. Each row targets a specific
// rule to verify it doesn't over-match.

// FALSE_POSITIVE_CASES, ADDITIONAL_ERROR_CASES, and ADDITIONAL_FALSE_POSITIVES
// live in tests/common/mod.rs so the grammar-diff in-tree corpus mirror
// (tests/grammar_corpus/in_tree/) can share them with these tests.

#[test]
fn false_positive_matrix() {
    for (sql, unexpected) in common::FALSE_POSITIVE_CASES {
        let diags = lint_sql(sql);
        assert!(
            !diags.iter().any(|d| d.message.contains(unexpected)),
            "False positive! `{unexpected}` found in errors for:\n  {sql}\n  Errors: {diags:?}"
        );
    }
}

#[test]
fn clean_statements_produce_zero_errors() {
    for (label, sql, _, _) in common::CLEAN_STATEMENTS {
        let diags = lint_sql(sql);
        assert!(
            diags.is_empty(),
            "[{label}] Clean SQL triggered errors:\n  SQL: {sql}\n  Errors: {diags:?}"
        );
    }
}

// ═══════════════════════════════════════════════════════════════════════
// 5. ADDITIONAL ERROR DETECTION
// ═══════════════════════════════════════════════════════════════════════

#[test]
fn additional_error_detection_matrix() {
    for (sql, expected) in common::ADDITIONAL_ERROR_CASES {
        let diags = lint_sql(sql);
        assert!(
            diags.iter().any(|d| d.message.contains(expected)),
            "Expected error containing {expected:?} for:\n  {sql}\n  got: {diags:?}"
        );
    }
}

#[test]
fn locale_expression_collation_is_rejected() {
    for sql in [
        "SELECT name COLLATE \"en_US\" FROM t;",
        "SELECT name COLLATE public.\"C\" FROM t;",
    ] {
        let diags = lint_sql(sql);
        assert!(
            diags.iter().any(|d| d.rule == LintRule::Collation),
            "Expected Collation diagnostic for:\n  {sql}\n  got: {diags:?}"
        );
    }
}

#[test]
fn additional_false_positive_matrix() {
    for (sql, unexpected) in common::ADDITIONAL_FALSE_POSITIVES {
        let diags = lint_sql(sql);
        assert!(
            !diags.iter().any(|d| d.message.contains(unexpected)),
            "Unexpected error containing {unexpected:?} for:\n  {sql}\n  got: {diags:?}"
        );
    }
}

#[test]
fn validated_supported_syntax_is_clean() {
    for sql in [
        "SELECT * FROM t FOR KEY SHARE;",
        "ALTER GROUP old_group RENAME TO new_group;",
        "ALTER USER old_user RENAME TO new_user;",
        "ALTER DEFAULT PRIVILEGES IN SCHEMA s GRANT SELECT ON TABLES TO PUBLIC;",
        "ALTER ROUTINE s.f() RENAME TO g;",
        "ALTER ROUTINE s.g() OWNER TO CURRENT_USER;",
        "ALTER ROUTINE s.g() SET SCHEMA other_schema;",
        "GRANT EXECUTE ON ROUTINE s.g() TO PUBLIC;",
        "REVOKE EXECUTE ON ROUTINE s.g() FROM PUBLIC;",
        "COMMENT ON ROUTINE s.g() IS 'routine comment';",
        "DROP ROUTINE other_schema.g();",
        "CREATE SCHEMA s CREATE SEQUENCE s.seq CACHE 1;",
        "CREATE SCHEMA s GRANT USAGE ON SCHEMA s TO PUBLIC;",
        "CREATE SCHEMA s REVOKE USAGE ON SCHEMA s FROM PUBLIC;",
    ] {
        let diags = lint_sql(sql);
        assert!(
            diags.is_empty(),
            "Supported DSQL SQL triggered diagnostics:\n  SQL: {sql}\n  Diagnostics: {diags:?}"
        );
    }
}

#[test]
fn plpgsql_routines_are_clean() {
    for sql in [
        "CREATE FUNCTION f() RETURNS INT LANGUAGE plpgsql AS $$ BEGIN RETURN 1; END $$;",
        "CREATE OR REPLACE FUNCTION s.f(a INT, b TEXT DEFAULT 'x') RETURNS INT AS $$ BEGIN RETURN a; END; $$ LANGUAGE PLPGSQL;",
        "CREATE FUNCTION f() RETURNS INT LANGUAGE \"plpgsql\" AS $$ BEGIN RETURN 1; END $$;",
        "CREATE FUNCTION f() RETURNS INT LANGUAGE 'plpgsql' AS $$ BEGIN RETURN 1; END $$;",
        "CREATE PROCEDURE p() LANGUAGE plpgsql AS $$ BEGIN NULL; END $$;",
        "CREATE OR REPLACE PROCEDURE s.p(a INT, language TEXT) LANGUAGE PLPGSQL AS $$ BEGIN INSERT INTO t VALUES (a); COMMIT; END $$;",
        "CREATE PROCEDURE p() LANGUAGE \"plpgsql\" AS 'BEGIN NULL; END';",
        "CREATE PROCEDURE p() AS $$ BEGIN NULL; END $$ LANGUAGE 'plpgsql';",
        "CREATE PROCEDURE p() LANGUAGE sql AS $$ INSERT INTO t VALUES (1) $$;",
        "DO $$ BEGIN NULL; END $$;",
        "DO LANGUAGE plpgsql $$ BEGIN NULL; END $$;",
        "do $$ BEGIN PERFORM 1; END $$ language PLPGSQL;",
        "CALL p();",
        "CALL s.p(1, 'x');",
    ] {
        let diags = lint_sql(sql);
        assert!(
            diags.is_empty(),
            "plpgsql routine triggered diagnostics:\n  SQL: {sql}\n  Diagnostics: {diags:?}"
        );
    }
}

#[test]
fn plpgsql_migration_lints_and_fixes_clean() {
    let sql = "CREATE TABLE t (id INT PRIMARY KEY);\n\
               CREATE FUNCTION f() RETURNS INT LANGUAGE plpgsql AS $$\n\
               DECLARE n INT;\n\
               BEGIN\n  SELECT count(*) INTO n FROM t;\n  RETURN n;\nEND\n$$;\n\
               CREATE PROCEDURE p(v INT) LANGUAGE plpgsql AS $$\n\
               BEGIN\n  INSERT INTO t VALUES (v);\n  COMMIT;\nEND\n$$;\n\
               DO $$ BEGIN PERFORM f(); END $$;\n\
               CALL p(1);\n";
    let diags = lint_sql(sql);
    assert!(diags.is_empty(), "{diags:?}");
    let fixed = fix_sql(sql);
    assert!(fixed.diagnostics.is_empty(), "{:?}", fixed.diagnostics);
    assert!(fixed.sql.contains("COMMIT;\nEND\n$$"), "{}", fixed.sql);
    assert!(lint_sql(&fixed.sql).is_empty(), "{}", fixed.sql);
}

#[test]
fn unsupported_routine_languages_name_the_language() {
    for (sql, rule, language) in [
        (
            "CREATE FUNCTION f() RETURNS INT LANGUAGE plperl AS $$ return 1; $$;",
            LintRule::UnsupportedCreateFunctionNonSql,
            "LANGUAGE plperl",
        ),
        (
            "CREATE FUNCTION f() RETURNS INT LANGUAGE c AS 'lib', 'f';",
            LintRule::UnsupportedCreateFunctionNonSql,
            "LANGUAGE c",
        ),
        (
            "CREATE PROCEDURE p() LANGUAGE C AS 'lib', 'p';",
            LintRule::UnsupportedCreateProcedure,
            "LANGUAGE C",
        ),
        (
            "CREATE OR REPLACE PROCEDURE p(language TEXT) LANGUAGE plperl AS $$ return; $$;",
            LintRule::UnsupportedCreateProcedure,
            "LANGUAGE plperl",
        ),
        (
            "DO LANGUAGE sql $$ SELECT 1 $$;",
            LintRule::UnsupportedDoNonPlpgsql,
            "LANGUAGE sql",
        ),
        (
            "DO $$ return; $$ LANGUAGE 'plperl';",
            LintRule::UnsupportedDoNonPlpgsql,
            "LANGUAGE plperl",
        ),
    ] {
        let diags = lint_sql(sql);
        assert_eq!(diags.len(), 1, "{sql}: {diags:?}");
        assert_eq!(diags[0].rule, rule, "{sql}: {diags:?}");
        assert!(diags[0].message.contains(language), "{sql}: {diags:?}");
    }
    let diags = lint_sql("SELECT 1;\nCREATE OR REPLACE\n  PROCEDURE p() LANGUAGE c AS 'lib', 'p';");
    assert_eq!(diags.len(), 1, "{diags:?}");
    assert_eq!(diags[0].line, 3, "{diags:?}");
}

#[test]
fn malformed_routines_are_parse_errors() {
    for sql in [
        "DO;",
        "DO LANGUAGE plpgsql;",
        "DO body;",
        "CREATE PROCEDURE p() LANGUAGE plpgsql;",
        "CREATE PROCEDURE p(a INT LANGUAGE plpgsql AS $$ BEGIN NULL; END $$;",
        "CREATE PROCEDURE p() LANGUAGE plpgsql AS $$ BEGIN NULL; END $$ GARBAGE;",
    ] {
        let diags = lint_sql(sql);
        assert!(
            diags.iter().any(|d| d.rule == LintRule::ParseError),
            "{sql}: {diags:?}"
        );
    }
}

#[test]
fn routines_with_a_quoted_body_need_a_language() {
    for sql in [
        "CREATE PROCEDURE p() AS $$ BEGIN NULL; END $$;",
        "CREATE FUNCTION f() RETURNS INT AS $$ SELECT 1 $$;",
    ] {
        let diags = lint_sql(sql);
        assert_eq!(diags.len(), 1, "{sql}: {diags:?}");
        assert_eq!(
            diags[0].rule,
            LintRule::MissingRoutineLanguage,
            "{sql}: {diags:?}"
        );
    }
    // A RETURN body is SQL without a LANGUAGE clause.
    assert!(lint_sql("CREATE FUNCTION f(a INT) RETURNS INT RETURN a + 1;").is_empty());
}

#[test]
fn plpgsql_exception_handlers_are_reported() {
    for sql in [
        "CREATE FUNCTION f() RETURNS INT LANGUAGE plpgsql AS $$ BEGIN RETURN 1; EXCEPTION WHEN others THEN RETURN 0; END $$;",
        "CREATE PROCEDURE p() LANGUAGE plpgsql AS $$ BEGIN INSERT INTO t VALUES (1); EXCEPTION WHEN unique_violation THEN NULL; END $$;",
        "DO $$ BEGIN PERFORM 1; exception when others then null; END $$;",
        "DO LANGUAGE plpgsql $body$ BEGIN PERFORM 1; EXCEPTION\n  WHEN others THEN NULL; END $body$;",
    ] {
        let diags = lint_sql(sql);
        assert_eq!(diags.len(), 1, "{sql}: {diags:?}");
        assert_eq!(
            diags[0].rule,
            LintRule::UnsupportedPlpgsqlExceptionBlock,
            "{sql}: {diags:?}"
        );
    }

    for sql in [
        "DO $$ BEGIN RAISE EXCEPTION 'bad id'; END $$;",
        "DO $$ BEGIN RAISE EXCEPTION USING ERRCODE = 'P0001'; END $$;",
        "DO $$ BEGIN RAISE NOTICE 'EXCEPTION WHEN others'; END $$;",
        "DO $$ BEGIN -- EXCEPTION WHEN others\n NULL; END $$;",
        "CREATE FUNCTION f() RETURNS TEXT LANGUAGE sql AS $$ SELECT 'EXCEPTION WHEN' $$;",
    ] {
        let diags = lint_sql(sql);
        assert!(diags.is_empty(), "{sql}: {diags:?}");
    }

    let diags = lint_sql(
        "SELECT 1;\nCREATE PROCEDURE p() LANGUAGE plpgsql AS $$\nBEGIN\n  RAISE EXCEPTION 'x';\nEXCEPTION\n  WHEN others THEN NULL;\nEND\n$$;",
    );
    assert_eq!(diags.len(), 1, "{diags:?}");
    assert_eq!(diags[0].line, 5, "{diags:?}");
}

#[test]
fn validated_identity_alter_semantics() {
    for cache in [1, 65536] {
        let sql = format!(
            "CREATE TABLE t (id BIGINT NOT NULL);\n\
             ALTER TABLE t ALTER COLUMN id ADD GENERATED ALWAYS AS IDENTITY (CACHE {cache});"
        );
        assert!(
            lint_sql(&sql).is_empty(),
            "Valid identity ALTER triggered diagnostics:\n{sql}\n{:?}",
            lint_sql(&sql)
        );
    }

    for (sql, expected) in [
        (
            "ALTER TABLE t ALTER COLUMN id ADD GENERATED ALWAYS AS IDENTITY;",
            "CACHE",
        ),
        (
            "ALTER TABLE t ALTER COLUMN id ADD GENERATED ALWAYS AS IDENTITY (CACHE 100);",
            "CACHE value",
        ),
        (
            "CREATE TABLE t (id INTEGER NOT NULL);\n\
             ALTER TABLE t ALTER COLUMN id ADD GENERATED ALWAYS AS IDENTITY (CACHE 1);",
            "BIGINT",
        ),
        (
            "CREATE TABLE t (id BIGINT);\n\
             ALTER TABLE t ALTER COLUMN id ADD GENERATED ALWAYS AS IDENTITY (CACHE 1);",
            "NOT NULL",
        ),
    ] {
        let diags = lint_sql(sql);
        assert!(
            diags.iter().any(|d| d.message.contains(expected)),
            "Expected {expected:?} diagnostic for:\n{sql}\nGot: {diags:?}"
        );
    }

    let fixed = fix_sql("ALTER TABLE t ALTER COLUMN id ADD GENERATED ALWAYS AS IDENTITY;").sql;
    assert!(
        fixed.contains("CACHE 1") && lint_sql(&fixed).is_empty(),
        "Identity ALTER fix did not add CACHE 1:\n{fixed}"
    );
}

#[test]
fn validated_numeric_index_and_primary_key_semantics() {
    for sql in [
        "CREATE TABLE t (n NUMERIC(1000, -1000));",
        "CREATE INDEX ASYNC idx_lower ON t ((lower(name)));",
        "CREATE TABLE t (id INT, CONSTRAINT t_check CHECK (id > 0));\n\
         ALTER TABLE t DROP CONSTRAINT t_check;",
        "CREATE TABLE t (id INT, CONSTRAINT t_unique UNIQUE (id));\n\
         ALTER TABLE t DROP CONSTRAINT t_unique;",
        "CREATE TABLE parent (id INT PRIMARY KEY);\n\
         CREATE TABLE t (id INT, parent_id INT, CONSTRAINT t_fk FOREIGN KEY (parent_id) REFERENCES parent(id));\n\
         ALTER TABLE t DROP CONSTRAINT t_fk;",
    ] {
        let diags = lint_sql(sql);
        assert!(
            diags.is_empty(),
            "Valid DSQL SQL triggered diagnostics:\n{sql}\n{diags:?}"
        );
    }

    for (sql, expected) in [
        ("CREATE TABLE t (n NUMERIC(1001, 0));", "numeric"),
        ("CREATE TABLE t (n NUMERIC(1000, 1001));", "numeric"),
        ("CREATE TABLE t (n NUMERIC(1000, -1001));", "numeric"),
        ("CREATE INDEX ASYNC idx_random ON t ((random()));", "random"),
        ("CREATE INDEX ASYNC idx_now ON t ((now()));", "now"),
        (
            "CREATE TABLE t (id UUID CONSTRAINT t_pkey PRIMARY KEY);\n\
             ALTER TABLE t DROP CONSTRAINT t_pkey;",
            "primary key",
        ),
        (
            "CREATE TABLE t (id UUID PRIMARY KEY);\n\
             ALTER TABLE t DROP COLUMN id;",
            "primary key",
        ),
    ] {
        let diags = lint_sql(sql);
        assert!(
            diags
                .iter()
                .any(|d| d.message.to_lowercase().contains(expected)),
            "Expected {expected:?} diagnostic for:\n{sql}\nGot: {diags:?}"
        );
    }
}

// ═══════════════════════════════════════════════════════════════════════
// 6. DDL TRANSACTION DETECTION
// ═══════════════════════════════════════════════════════════════════════

#[test]
fn multi_ddl_in_transaction_detected() {
    let sql = "BEGIN;\nCREATE TABLE a (id INT);\nCREATE TABLE b (id INT);\nCOMMIT;";
    let diags = lint_sql(sql);
    assert!(
        diags.iter().any(|d| d.message.contains("2 DDL statements")),
        "Should detect 2 DDL in one transaction: {diags:?}"
    );
}

#[test]
fn three_ddl_in_transaction_detected() {
    let sql = "BEGIN;\nCREATE TABLE a (id INT);\nCREATE TABLE b (id INT);\nCREATE INDEX ASYNC idx ON a(id);\nCOMMIT;";
    let diags = lint_sql(sql);
    assert!(
        diags.iter().any(|d| d.message.contains("3 DDL statements")),
        "Should detect 3 DDL in one transaction: {diags:?}"
    );
}

#[test]
fn clean_multi_statement_cases_produce_no_ddl_transaction_errors() {
    for (label, sql, _cleanup) in common::CLEAN_MULTI_STATEMENT_CASES {
        let diags = lint_sql(sql);
        assert!(
            !diags.iter().any(|d| d.message.contains("DDL statements")),
            "[{label}] Clean multi-statement case triggered DDL transaction error:\n  SQL: {sql}\n  Errors: {diags:?}"
        );
    }
}

#[test]
fn multiple_transactions_each_checked() {
    let sql = "BEGIN;\nCREATE TABLE a (id INT);\nCREATE TABLE b (id INT);\nCOMMIT;\nBEGIN;\nCREATE TABLE c (id INT);\nCOMMIT;";
    let diags = lint_sql(sql);
    let ddl_txn_diags: Vec<_> = diags
        .iter()
        .filter(|d| d.message.contains("DDL statements"))
        .collect();
    assert_eq!(
        ddl_txn_diags.len(),
        1,
        "Only the first transaction should be flagged: {ddl_txn_diags:?}"
    );
}

#[test]
fn alter_and_drop_count_as_ddl() {
    let sql = "BEGIN;\nALTER TABLE t ADD COLUMN x TEXT;\nDROP TABLE IF EXISTS old_t;\nCOMMIT;";
    let diags = lint_sql(sql);
    assert!(
        diags.iter().any(|d| d.message.contains("2 DDL statements")),
        "ALTER TABLE and DROP TABLE should both count as DDL: {diags:?}"
    );
}

#[test]
fn rollback_terminates_transaction_no_bleed() {
    let sql = "BEGIN;\nCREATE TABLE a (id INT);\nCREATE TABLE b (id INT);\nROLLBACK;\nBEGIN;\nCREATE TABLE c (id INT);\nCOMMIT;";
    let diags = lint_sql(sql);
    let ddl_txn_diags: Vec<_> = diags
        .iter()
        .filter(|d| d.message.contains("DDL statements"))
        .collect();
    assert!(
        ddl_txn_diags.is_empty(),
        "Rolled-back transaction should not be flagged, and DDL count must not bleed: {ddl_txn_diags:?}"
    );
}

#[test]
fn begin_without_commit_no_diagnostic() {
    let sql = "BEGIN;\nCREATE TABLE a (id INT);\nCREATE TABLE b (id INT);";
    let diags = lint_sql(sql);
    assert!(
        !diags.iter().any(|d| d.message.contains("DDL statements")),
        "Unclosed transaction should not be flagged: {diags:?}"
    );
}

#[test]
fn truncate_counts_as_ddl() {
    let sql = "BEGIN;\nCREATE TABLE a (id INT);\nTRUNCATE TABLE a;\nCOMMIT;";
    let diags = lint_sql(sql);
    assert!(
        diags.iter().any(|d| d.message.contains("2 DDL statements")),
        "TRUNCATE should count as DDL: {diags:?}"
    );
}

#[test]
fn nested_begin_does_not_reset_ddl_count() {
    // PostgreSQL/DSQL treats BEGIN inside an open transaction as a no-op warning.
    // Both DDLs are in the same transaction.
    let sql = "BEGIN;\nCREATE TABLE a (id INT);\nBEGIN;\nCREATE TABLE b (id INT);\nCOMMIT;";
    let diags = lint_sql(sql);
    assert!(
        diags.iter().any(|d| d.message.contains("2 DDL statements")),
        "Nested BEGIN is a no-op — both DDLs are in the same transaction: {diags:?}"
    );
}

#[test]
fn parse_error_inside_transaction_warns() {
    let sql = "BEGIN;\nCREATE TABLE a (id INT);\nNOT VALID SQL ???;\nCOMMIT;";
    let diags = lint_sql(sql);
    assert!(
        diags.iter().any(|d| d
            .message
            .contains("Cannot parse statement inside transaction")),
        "Should warn about unparseable statement inside transaction: {diags:?}"
    );
}

#[test]
fn catalog_ddl_transactions_are_detected() {
    for (label, ddl) in common::CATALOG_DDL_CASES {
        for body in [
            format!("{ddl}\nCREATE TABLE t (id UUID PRIMARY KEY);"),
            format!("CREATE TABLE t (id UUID PRIMARY KEY);\n{ddl}"),
        ] {
            let sql = format!("-- migration\nBEGIN;\n{body}\nCOMMIT;");
            let diags = lint_sql(&sql);
            let txn: Vec<_> = diags
                .iter()
                .filter(|d| d.rule == LintRule::MultiDdlTransaction)
                .collect();
            assert_eq!(txn.len(), 1, "[{label}] {sql}\n{diags:?}");
            assert_eq!(txn[0].line, 2, "[{label}] transaction start line");
            assert!(
                txn[0].message.contains("2 DDL statements"),
                "[{label}] {txn:?}"
            );
            assert!(
                !diags.iter().any(|d| d.rule == LintRule::ParseError),
                "[{label}] {diags:?}"
            );
        }
    }
}

#[test]
fn catalog_ddl_mixed_with_dml_is_detected() {
    for (label, ddl) in common::CATALOG_DDL_CASES {
        let sql = format!("BEGIN;\n{ddl}\nINSERT INTO t VALUES (gen_random_uuid());\nCOMMIT;");
        let diags = lint_sql(&sql);
        let mixed: Vec<_> = diags
            .iter()
            .filter(|d| d.rule == LintRule::MixedDdlDmlTransaction)
            .collect();
        assert_eq!(mixed.len(), 1, "[{label}] {diags:?}");
        assert!(
            mixed[0].message.contains("1 DDL, 1 DML"),
            "[{label}] {mixed:?}"
        );
    }
}

#[test]
fn catalog_ddl_transaction_boundaries_stay_clean() {
    for (label, ddl) in common::CATALOG_DDL_CASES {
        for sql in [
            format!("{ddl}\nCREATE TABLE t (id UUID PRIMARY KEY);"),
            format!(
                "BEGIN;\n{ddl}\nCOMMIT;\nBEGIN;\nCREATE TABLE t (id UUID PRIMARY KEY);\nCOMMIT;"
            ),
            format!("BEGIN;\n{ddl}\nSELECT 1;\nCOMMIT;"),
        ] {
            let diags = lint_sql(&sql);
            assert!(diags.is_empty(), "[{label}] {sql}\n{diags:?}");
        }
    }
    let sql = "BEGIN; CREATE SCHEMA app CREATE SEQUENCE app.seq CACHE 1 GRANT USAGE ON SCHEMA app TO PUBLIC; COMMIT;";
    assert!(
        lint_sql(sql).is_empty(),
        "a CREATE SCHEMA with nested elements is one DDL"
    );
}

#[test]
fn supported_aws_iam_statements_are_clean() {
    for sql in [
        "AWS IAM GRANT app_role TO 'arn:aws:iam::123456789012:role/app';",
        "AWS IAM REVOKE app_role FROM 'arn:aws:iam::123456789012:role/app';",
        r#"AWS IAM GRANT "App Role", reader TO 'arn:aws:iam::123456789012:role/app', E'arn:aws:iam::123456789012:user/reader';"#,
        "aws /* mapping */ iam grant app_role to $arn$arn:aws:iam::123456789012:role/app$arn$;",
    ] {
        assert!(lint_sql(sql).is_empty(), "{sql}\n{:?}", lint_sql(sql));
    }
}

#[test]
fn malformed_aws_iam_statements_report_parse_errors() {
    for sql in [
        "AWS IAM GRANT app_role FROM 'arn:aws:iam::123456789012:role/app';",
        "AWS IAM REVOKE app_role TO 'arn:aws:iam::123456789012:role/app';",
        "AWS IAM GRANT 'app_role' TO 'arn:aws:iam::123456789012:role/app';",
        r#"AWS IAM GRANT app_role TO "arn:aws:iam::123456789012:role/app";"#,
        "AWS IAM GRANT app_role TO 123;",
    ] {
        let diags = lint_sql(sql);
        assert_eq!(diags.len(), 1, "{sql}\n{diags:?}");
        assert_eq!(diags[0].rule, LintRule::ParseError, "{sql}");
    }
}

#[test]
fn isolation_configuration_assignments_are_unfixable() {
    for sql in [
        "SET default_transaction_isolation = 'serializable';",
        "SET SESSION default_transaction_isolation TO 'SERIALIZABLE';",
        "SET LOCAL transaction_isolation = 'serializable';",
        "SET TRANSACTION_ISOLATION TO 'serializable';",
        "SET \"transaction_isolation\" TO 'serializable';",
        "SET \"DEFAULT_TRANSACTION_ISOLATION\" = 'serializable';",
        "SET default_transaction_isolation = 'repeatable read';",
        "SET transaction_isolation = DEFAULT;",
    ] {
        let diags = lint_sql(sql);
        assert_eq!(diags.len(), 1, "{sql}\n{diags:?}");
        assert_eq!(diags[0].rule, LintRule::SetTransaction, "{sql}");
        assert!(
            matches!(diags[0].fix_result, dsql_lint::FixResult::Unfixable),
            "{sql}"
        );
    }
}

#[test]
fn isolation_configuration_diagnostic_uses_variable_line() {
    let sql = "SELECT 1;\nSET LOCAL\n  \"transaction_isolation\" TO 'serializable';";
    let diags = lint_sql(sql);
    assert_eq!(diags.len(), 1, "{diags:?}");
    assert_eq!(diags[0].rule, LintRule::SetTransaction);
    assert_eq!(diags[0].line, 3);
}

#[test]
fn supported_session_characteristics_are_clean() {
    for sql in [
        "SET SESSION CHARACTERISTICS AS TRANSACTION ISOLATION LEVEL REPEATABLE READ;",
        "SET SESSION CHARACTERISTICS AS TRANSACTION READ ONLY;",
        "SET SESSION CHARACTERISTICS AS TRANSACTION READ WRITE;",
        "SET SESSION CHARACTERISTICS AS TRANSACTION ISOLATION LEVEL REPEATABLE READ, READ ONLY;",
    ] {
        assert!(lint_sql(sql).is_empty(), "{sql}\n{:?}", lint_sql(sql));
    }
}

#[test]
fn unsupported_session_characteristics_are_still_flagged() {
    for (sql, rule) in [
        (
            "SET SESSION CHARACTERISTICS AS TRANSACTION ISOLATION LEVEL SERIALIZABLE;",
            LintRule::TransactionIsolation,
        ),
        (
            "SET SESSION CHARACTERISTICS AS TRANSACTION ISOLATION LEVEL READ COMMITTED;",
            LintRule::TransactionIsolation,
        ),
        (
            "SET SESSION CHARACTERISTICS AS TRANSACTION DEFERRABLE;",
            LintRule::ParseError,
        ),
        (
            "SET SESSION CHARACTERISTICS AS TRANSACTION NOT DEFERRABLE;",
            LintRule::ParseError,
        ),
        (
            "SET TRANSACTION ISOLATION LEVEL REPEATABLE READ;",
            LintRule::SetTransaction,
        ),
    ] {
        let diags = lint_sql(sql);
        assert_eq!(diags.len(), 1, "{sql}\n{diags:?}");
        assert_eq!(diags[0].rule, rule, "{sql}");
    }
}

#[test]
fn unrelated_settings_and_serializable_values_are_not_isolation_errors() {
    for sql in [
        "SET application_name = 'serializable';",
        "SET custom.transaction_isolation = 'serializable';",
        "SELECT 'serializable' AS transaction_isolation;",
    ] {
        assert!(lint_sql(sql).is_empty(), "{sql}\n{:?}", lint_sql(sql));
    }
}

#[test]
fn malformed_session_characteristics_are_not_normalized() {
    for sql in [
        "SET CHARACTERISTICS AS TRANSACTION READ ONLY;",
        "SET LOCAL CHARACTERISTICS AS TRANSACTION ISOLATION LEVEL REPEATABLE READ;",
        "SET GLOBAL CHARACTERISTICS AS TRANSACTION ISOLATION LEVEL SERIALIZABLE;",
        "SET SESSION CHARACTERISTICS AS TRANSACTION;",
    ] {
        let diagnostics = lint_sql(sql);
        assert_eq!(diagnostics.len(), 1, "{sql}\n{diagnostics:?}");
        assert_eq!(diagnostics[0].rule, LintRule::ParseError, "{sql}");
        let fixed = fix_sql(sql);
        assert_eq!(
            fixed.sql,
            format!("{sql}\n"),
            "malformed scope must not be rewritten"
        );
        assert_eq!(fixed.diagnostics.len(), 1, "{sql}\n{:?}", fixed.diagnostics);
        assert_eq!(fixed.diagnostics[0].rule, LintRule::ParseError, "{sql}");
        assert!(matches!(
            fixed.diagnostics[0].fix_result,
            dsql_lint::FixResult::Unfixable
        ));
    }
}

// ═══════════════════════════════════════════════════════════════════════
// 7. FIXTURE-BASED TESTS
// ═══════════════════════════════════════════════════════════════════════

/// Every supported DSQL type, constraint, and valid DDL pattern in one file.
/// Must produce zero errors.
#[test]
fn fixture_clean_all_types() {
    let sql = include_str!("fixtures/clean_all_types.sql");
    let diags = lint_sql(sql);
    assert!(
        diags.is_empty(),
        "clean_all_types.sql should have zero errors, got:\n{diags:#?}"
    );
}

/// Realistic migration with known incompatibilities — verify each is caught.
#[test]
fn fixture_sample_migration() {
    let sql = include_str!("fixtures/sample_migration.sql");
    let diags = lint_sql(sql);

    let expected = &[
        "SERIAL",
        "TRUNCATE",
        "TEMPORARY",
        "array",
        "ASYNC",
        "INHERITS",
        "TEMPORARY VIEW",
        "SAVEPOINT",
        "ROLLBACK TO SAVEPOINT",
        "CREATE DATABASE",
    ];
    for msg in expected {
        assert!(
            diags.iter().any(|d| d.message.contains(msg)),
            "sample_migration.sql: missing expected error containing {msg:?}\n  got: {diags:#?}"
        );
    }

    // Valid DML in the fixture should not produce errors
    assert!(
        !diags.iter().any(|d| d.message.contains("INSERT")
            || d.message.contains("SELECT")
            || d.message.contains("DELETE")),
        "DML should not produce errors: {diags:#?}"
    );
}

// ═══════════════════════════════════════════════════════════════════════
// 8. LINT RULE COVERAGE ENFORCEMENT
// ═══════════════════════════════════════════════════════════════════════
// The exhaustive match in `fixture_for_rule` is the primary enforcement:
// a new LintRule variant without a match arm = compile error. This test
// validates that every non-None fixture actually produces the expected
// diagnostic, catching stale or wrong SQL/message pairs.

#[test]
fn lint_rule_mapping_produces_expected_diagnostics() {
    for rule in LintRule::iter() {
        if let Some(fix) = common::fixture_for_rule(rule) {
            let diags = lint_sql(fix.sql);
            assert!(
                diags.iter().any(|d| d.rule == rule && d.message.contains(fix.expected_msg_substr)),
                "Rule {rule:?} fixture doesn't trigger expected diagnostic.\n  SQL: {}\n  Expected: {}\n  Got: {diags:?}",
                fix.sql, fix.expected_msg_substr,
            );
        }
    }
}
