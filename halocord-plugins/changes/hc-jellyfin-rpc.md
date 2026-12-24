- **Jellyfin RPC 0.2.0:** security fix. The cover link in your activity had your server's API key in
  it, where anyone who can see your activity could read it. The key now stays out of the link. If you
  used covers before, delete that key in Jellyfin's dashboard and make a new one.
