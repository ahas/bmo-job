-- From version 12: an item's close record, the list of where its closes stand, and the first stage of a work
-- order that works on the live system (docs/api.md, 「Where its closes stand」 and 「Work orders and
-- tasks」). An item standing with its closes written as a pair of labels takes a record of the same closes, and
-- those labels are taken back: the record is the one place a close is kept, and no reader judges a merge by a
-- label. The record is made before the labels go, and a close left `waiting-live` by an older service waits for
-- its batch like any other. Entries stand by repository name, which is the order the labels were kept in; the
-- next close of such an item writes them in the order its change goes live.

ALTER TABLE items ADD COLUMN close_record TEXT NOT NULL DEFAULT '[]';
ALTER TABLE work_orders ADD COLUMN live_stage INTEGER;

UPDATE items
   SET close_record = COALESCE((
         SELECT json_group_array(
                  json_object(
                    'repository', NULLIF(substr(key, 13), ''),
                    'phase', CASE json_extract(items.labels, '$."' || key || '"')
                               WHEN 'waiting-live' THEN 'waiting-batch'
                               ELSE json_extract(items.labels, '$."' || key || '"')
                             END,
                    'commit', json_extract(
                                items.labels,
                                '$."close-commit'
                                  || CASE WHEN substr(key, 13) = '' THEN ''
                                          ELSE ':' || substr(key, 13) END
                                  || '"'
                              )
                  ))
           FROM json_each(items.labels)
          WHERE (key = 'close-phase' OR key LIKE 'close-phase:%')
            AND json_extract(items.labels, '$."' || key || '"')
                IN ('testing', 'waiting-batch', 'waiting-live')
            -- The pair with no repository summed the repository's pairs up for a reader of one commit; the
            -- record states each repository once, so it is carried only where the item names no repository.
            AND (
              key <> 'close-phase'
              OR NOT EXISTS (
                SELECT 1 FROM json_each(items.labels) AS other WHERE other.key LIKE 'close-phase:%'
              )
            )
       ), '[]')
 WHERE labels LIKE '%"close-phase%';

UPDATE items
   SET labels = COALESCE((
         SELECT json_group_object(key, value)
           FROM json_each(items.labels)
          WHERE key <> 'close-phase'
            AND key <> 'close-commit'
            AND key NOT LIKE 'close-phase:%'
            AND key NOT LIKE 'close-commit:%'
       ), '{}')
 WHERE labels LIKE '%"close-phase%' OR labels LIKE '%"close-commit%';
