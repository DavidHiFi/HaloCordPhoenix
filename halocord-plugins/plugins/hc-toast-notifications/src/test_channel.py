"""Exercise the notification lookup with synthetic Phoenix cache rows."""

import json
from pathlib import Path
import sqlite3
import unittest


QUERY = Path(__file__).with_name("channel.sql").read_text(encoding="utf-8")


class ChannelSettingsTests(unittest.TestCase):
    def setUp(self):
        self.db = sqlite3.connect(":memory:")
        self.addCleanup(self.db.close)
        self.db.executescript("""
            CREATE TABLE channels (k TEXT PRIMARY KEY, v BLOB) WITHOUT ROWID;
            CREATE TABLE guilds (k TEXT PRIMARY KEY, v BLOB) WITHOUT ROWID;
            CREATE TABLE users (k TEXT PRIMARY KEY, v BLOB) WITHOUT ROWID;
            CREATE TABLE user_guild_settings (k TEXT PRIMARY KEY, v BLOB) WITHOUT ROWID;
        """)

    def channel(self, guild, channel):
        return self.db.execute(
            QUERY, (f"{guild:020}", str(channel), f"{guild:020}:{channel:020}", f"{channel:020}")
        ).fetchone()

    def test_private_types_use_both_key_shapes_and_group_recipients(self):
        self.db.execute(
            "INSERT INTO channels VALUES (?, ?)", (f"{0:020}:{11:020}", b'{"type":1}')
        )
        self.db.execute(
            "INSERT INTO channels VALUES (?, ?)",
            (
                f"{12:020}",
                b'{"type":3,"name":" ","recipients":["80",{"id":"81","username":"Jo"},"82","83"]}',
            ),
        )
        self.db.executemany(
            "INSERT INTO users VALUES (?, ?)",
            ((f"{user:020}", json.dumps({"username": name}).encode("utf-8"))
             for user, name in [(80, "Max"), (82, "Ari"), (83, "Rae")]),
        )
        self.db.execute(
            "INSERT INTO user_guild_settings VALUES (?, ?)",
            (f"{0:020}", b'{"channel_overrides":[{"channel_id":"11","muted":true}]}'),
        )
        self.assertEqual(self.channel(0, 11), (1, None, None, 1, None, None))
        self.assertEqual(self.channel(0, 12), (3, "Max, Jo, Ari", None, 0, None, None))
        self.assertEqual(self.channel(0, 13), (None, None, None, 0, None, None))

    def test_thread_inherits_mutes_through_its_parent_channel(self):
        self.db.execute(
            "INSERT INTO guilds VALUES (?, ?)", (f"{5:020}", b'{"properties":{"name":"Club"}}')
        )
        self.db.executemany(
            "INSERT INTO channels VALUES (?, ?)",
            [
                (f"{5:020}:{22:020}", b'{"type":11,"name":"plans","parent_id":"21"}'),
                (f"{5:020}:{21:020}", b'{"type":0,"name":"chat","parent_id":20}'),
                (f"{5:020}:{23:020}", b'{"type":0,"name":"elsewhere"}'),
            ],
        )
        self.db.execute(
            "INSERT INTO user_guild_settings VALUES (?, ?)",
            (f"{5:020}", b'{"message_notifications":0,"channel_overrides":{"20":{"muted":true},"22":{"message_notifications":1}}}'),
        )
        self.assertEqual(self.channel(5, 22), (11, "plans", "Club", 1, 1, 0))
        self.assertEqual(self.channel(5, 23), (0, "elsewhere", "Club", 0, None, 0))

    def test_expired_mutes_do_not_hide_new_messages(self):
        self.db.executemany(
            "INSERT INTO user_guild_settings VALUES (?, ?)",
            [
                (f"{8:020}", b'{"muted":true,"mute_config":{"end_time":"2000-01-01T00:00:00Z"},"message_notifications":1,"channel_overrides":[{"channel_id":31,"muted":true,"mute_config":{"end_time":"2999-01-01T00:00:00Z"},"message_notifications":0}]}'),
                (f"{9:020}", b'{"muted":true,"mute_config":{"end_time":null}}'),
            ],
        )
        self.assertEqual(self.channel(8, 30), (None, None, None, 0, None, 1))
        self.assertEqual(self.channel(8, 31), (None, None, None, 1, 0, 1))
        self.assertEqual(self.channel(9, 30), (None, None, None, 1, None, None))


if __name__ == "__main__":
    unittest.main()
