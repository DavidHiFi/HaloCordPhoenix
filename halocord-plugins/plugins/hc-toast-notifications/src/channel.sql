WITH
   channel AS (
      SELECT CAST(v AS TEXT) AS data FROM channels
      WHERE k IN (?3, CASE WHEN ?1 = '00000000000000000000' THEN ?4 END)
      ORDER BY k = ?3 DESC LIMIT 1
   ),
   parent AS (
      SELECT json_extract(CAST(v AS TEXT), '$.parent_id') AS category FROM channels
      WHERE k = ?1 || ':' || printf('%020d', (SELECT json_extract(data, '$.parent_id') FROM channel))
   ),
   prefs AS (
      SELECT CAST(v AS TEXT) AS data FROM user_guild_settings WHERE k = ?1
   ),
   overrides AS (
      SELECT value AS data, COALESCE(CAST(json_extract(value, '$.channel_id') AS TEXT), CAST(key AS TEXT)) AS id
      FROM prefs, json_each(prefs.data, '$.channel_overrides')
   ),
   mutes AS (
      SELECT data FROM prefs WHERE ?1 != '00000000000000000000'
      UNION ALL
      SELECT data FROM overrides WHERE id IN (
         ?2,
         (SELECT CAST(json_extract(data, '$.parent_id') AS TEXT) FROM channel),
         (SELECT CAST(category AS TEXT) FROM parent)
      )
   )
SELECT
   (SELECT json_extract(data, '$.type') FROM channel),
   (SELECT COALESCE(NULLIF(trim(json_extract(data, '$.name')), ''),
      CASE WHEN json_extract(data, '$.type') = 3 THEN (
         SELECT group_concat(name, ', ') FROM (
            SELECT COALESCE(
               CASE WHEN r.type = 'object' THEN json_extract(r.value, '$.username') END,
               (SELECT json_extract(CAST(u.v AS TEXT), '$.username') FROM users u
                WHERE u.k = printf('%020d', CASE WHEN r.type = 'object' THEN json_extract(r.value, '$.id') ELSE r.value END))
            ) AS name
            FROM json_each(COALESCE(json_extract(channel.data, '$.recipients'), json_extract(channel.data, '$.recipient_ids'))) r
            LIMIT 3
         )
      ) END) FROM channel),
   (SELECT COALESCE(json_extract(CAST(v AS TEXT), '$.name'), json_extract(CAST(v AS TEXT), '$.properties.name'))
      FROM guilds WHERE k = ?1),
   EXISTS (
      SELECT 1 FROM mutes WHERE json_extract(data, '$.muted') = 1
      AND COALESCE(julianday(json_extract(data, '$.mute_config.end_time')) > julianday('now'), 1)
   ),
   (SELECT json_extract(data, '$.message_notifications') FROM overrides WHERE id = ?2 LIMIT 1),
   (SELECT json_extract(data, '$.message_notifications') FROM prefs)
