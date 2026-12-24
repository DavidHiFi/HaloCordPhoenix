WITH
   channel AS (
      SELECT CAST(v AS TEXT) AS data FROM channels WHERE k = ?1 || ':' || ?3
   ),
   prefs AS (
      SELECT CAST(v AS TEXT) AS data FROM user_guild_settings WHERE k = ?1
   ),
   mutes AS (
      SELECT data FROM prefs WHERE ?1 != '00000000000000000000'
      UNION ALL
      SELECT o.value FROM prefs, json_each(prefs.data, '$.channel_overrides') o
      WHERE COALESCE(CAST(json_extract(o.value, '$.channel_id') AS TEXT), CAST(o.key AS TEXT))
         IN (?2, (SELECT CAST(json_extract(data, '$.parent_id') AS TEXT) FROM channel))
   )
SELECT
   EXISTS (SELECT 1 FROM mutes WHERE json_extract(data, '$.muted') = 1
      AND COALESCE(julianday(json_extract(data, '$.mute_config.end_time')) > julianday('now'), 1)),
   (SELECT json_extract(data, '$.name') FROM channel)
