-- name: get-all-names
SELECT name
FROM items
ORDER BY id;

-- name: get-item^
SELECT name, note, seen FROM items WHERE name = :name LIMIT 1;

-- name: add-item!
INSERT INTO items (name) VALUES (:name);
