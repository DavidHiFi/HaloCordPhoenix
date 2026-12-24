- **Audiobookshelf RPC 0.2.0:** security fix. The cover link in your activity had your sign-in token in
  it, where anyone who can see your activity could read it. The token now stays out of the link. If
  you used it before, change your Audiobookshelf password and sign out its other sessions. A server
  too old to give out covers without a sign-in shows no cover.
