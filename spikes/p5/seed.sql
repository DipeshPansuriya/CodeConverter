-- Our own test data; the tables are written by reading the sources, not by running them.
CREATE DATABASE sample;
CREATE DATABASE planted;
\connect sample
CREATE TABLE tags (tag text PRIMARY KEY);
CREATE TABLE users (id serial PRIMARY KEY, username text UNIQUE NOT NULL, email text NOT NULL,
  salt text NOT NULL DEFAULT '', hashed_password text NOT NULL DEFAULT '', bio text NOT NULL DEFAULT '',
  image text, created_at timestamptz NOT NULL DEFAULT now(), updated_at timestamptz NOT NULL DEFAULT now());
INSERT INTO users (username, email, bio, image) VALUES ('ann ü', 'ann@example.test', 'hi', NULL);
\connect planted
CREATE TABLE items (id serial PRIMARY KEY, name text, note text, seen timestamptz);
