-- The pantry remembers the day each food was bought. What was entered without one counts as bought
-- on the day of this change.
UPDATE account
SET preferences = json_set(preferences, '$.pantry', (
    SELECT json_group_object(value, date('now')) FROM json_each(preferences, '$.pantry')
))
WHERE json_type(preferences, '$.pantry') = 'array';
