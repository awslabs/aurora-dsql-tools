-- A migration file with various DSQL incompatibilities.
-- Used by fixture_sample_migration test to verify each is caught.

-- Should pass: valid DSQL
CREATE TABLE tenants (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    name VARCHAR(255) NOT NULL
);

-- SERIAL type (error)
CREATE TABLE users (
    id SERIAL PRIMARY KEY,
    name TEXT
);

-- Supported inline FOREIGN KEY
CREATE TABLE orders (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    user_id UUID,
    FOREIGN KEY (user_id) REFERENCES users(id)
);

-- JSONB is supported in DSQL — should NOT produce an error
CREATE TABLE events (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    payload JSONB
);

-- TRUNCATE (error)
TRUNCATE TABLE events;

-- TEMP TABLE (error)
CREATE TEMP TABLE scratch (val INT);

-- Array type (error)
CREATE TABLE tags (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    labels TEXT[]
);

-- Sync CREATE INDEX — should require ASYNC (error)
CREATE INDEX idx_orders ON orders(user_id);

-- INHERITS (error)
CREATE TABLE child_table (extra INT) INHERITS (tenants);

-- CREATE TEMPORARY VIEW (error)
CREATE TEMPORARY VIEW tv AS SELECT 1;

-- CREATE DATABASE (error)
CREATE DATABASE mydb;

-- Valid DML (should NOT error)
INSERT INTO tenants (id, name) VALUES (gen_random_uuid(), 'Acme Corp');
SELECT * FROM tenants WHERE name = 'Acme Corp';
DELETE FROM events WHERE id = gen_random_uuid();

-- SAVEPOINT, ROLLBACK TO SAVEPOINT, and RELEASE SAVEPOINT are supported in
-- DSQL — should NOT produce an error
BEGIN;
INSERT INTO tenants (id, name) VALUES (gen_random_uuid(), 'Initech');
SAVEPOINT sp1;
INSERT INTO tenants (id, name) VALUES (gen_random_uuid(), 'Initrode');
ROLLBACK TO SAVEPOINT sp1;
SAVEPOINT sp2;
INSERT INTO tenants (id, name) VALUES (gen_random_uuid(), 'Globex');
RELEASE SAVEPOINT sp2;
COMMIT;
