-- USERDEFn declarations from imported ADIF headers, so an export can declare
-- the user-defined fields its records carry. One row per field name; the first
-- declaration seen is kept. The rowid keeps the order they were first seen.
CREATE TABLE user_defs (
    name TEXT PRIMARY KEY,
    type_indicator TEXT,
    value_spec TEXT
);
