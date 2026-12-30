-- From version 24: the merged items of a carrier are read by it (docs/api.md, "Items").

CREATE INDEX items_by_merged_into ON items (merged_into);
