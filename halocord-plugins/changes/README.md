# Change notes

Each pull request adds one file here, named after its branch or plugin, such as
`hc-voice-count.md`, holding the CHANGELOG lines for that change:

```
- **Voice Count:** new plugin that shows how many people sit in each voice channel.
```

Never edit CHANGELOG.md in a pull request. After a merge to main, the Lists job runs
`cargo hcs changelog`, which moves these lines under Unreleased and deletes the files.
