-- Our own rows, in the tables the sample's own migrations made.
INSERT INTO users (username, email, bio, image, salt, hashed_password) SELECT v.*, '', '' FROM (VALUES
  ('ann ü', 'ann@example.test', 'hi', NULL),
  ('bo', 'bo@example.test', E'line\nbreak "q" \\ </x> \u2028 \u007f 日本 🎈', 'https://example.test/a b.png'),
  ('', 'empty@example.test', '', ''),
  ('bad mail', 'not-a-mail', '', NULL),
  ('15', 'num@example.test', '', NULL),
  ('True', 'true@example.test', '', NULL)) AS v(username, email, bio, image);
