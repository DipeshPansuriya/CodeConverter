# Replaces the case functions named in $drop (space separated) by a "not built" line.
BEGIN { n = split(drop, a, " "); for (i = 1; i <= n; i++) gone[a[i]] = 1 }
/^\/\/@case / && ($2 in gone) { print "#[allow(non_snake_case)]\nasync fn " $2 "() {\n    not_built();\n}"; skip = 1; next }
/^\/\/@end / && skip { skip = 0; next }
!skip { print }
