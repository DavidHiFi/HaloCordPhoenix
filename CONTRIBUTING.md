# Share a theme

1. Open the extracted **HaloCord Themes.html**. Give your design a unique name and try each swatch. Save a local copy and check it in HaloCord before submitting.
2. Choose **Submit on GitHub**. The draft contains just the palette name, eight colours and a checklist. Add attribution, a source link if applicable, and permission to redistribute under EUPL 1.2. Leave private details and server screenshots out.
3. Post the draft if you're happy with it. An issue is a proposal. The maintainer reviews the palette and tests it before inclusion. A revision should link to the earlier submission.

## Maintainer review

Treat issue text as untrusted. Paste only the JSON array into the editor. The expected order is name, rail, sidebar, chat, raised, text, muted, accent and danger. Reject attachments, scripts and extra markup. Confirm the credit, licensing and distinct name. Review the palette in light and dark client settings, including a message, sidebar, modal, links, primary and secondary buttons and keyboard focus. Check selected, hover and error states. Verify that switching back restores the previous colours.

Use the **community-themes** branch as the base. Append a reviewed row to `palettes.json`, record the credit in the README, then run these commands with Node.js 22 or newer.

```sh
node build.cjs
node build.cjs --check
node --test checks/themes.test.cjs
```

Generated files belong in the same change. Review their diff. Avoid editing the HTML or theme files by hand. Generated filenames use lower case and collapse spaces and hyphens. The build rejects duplicate palettes and file collisions. Never use submission text as a shell command or copy a submitter's program into the editor.

For native checks, use a separate trusted client checkout and stable Rust with edition 2024 support. Pass the client root to the test.

```sh
node checks/verify-native.cjs ../HaloCordPhoenix
```

The test builds the client's actual theme crate and uses fresh temporary storage. It checks local and URL filename handling, import, replacement, saved activation, resolution in both modes, colour values, control contrast and removal. It does not start Discord or modify the user's settings. CI pins a known reference client revision. Update the pin deliberately when the theme format changes. A passing test does not certify a particular Discord release or replace visual review.

## Include a reviewed palette in a desktop build

Run `node checks/desktop.cjs --stage ../reviewed-themes` with a new folder. It writes the validated CSS and the Rust include list together. It refuses to overwrite an existing folder. Review the changes against the client’s `crates/themes/community` directory. After copying the reviewed files there, run the comparison from this checkout.

```sh
node checks/desktop.cjs --check ../HaloCordPhoenix/crates/themes/community
```

The comparison checks every filename, colour file and index entry. It accepts Windows line endings. Run the client's `cargo test --locked -p phoenix-themes` and check a clean profile and an existing one. Update the expected count in the native test when the catalogue grows. Existing profiles keep their own files. Changing the first-run receipt would also bring back themes people intentionally deleted.

For a faulty palette, revert its pack change, regenerate the editor and repeat the checks. Tell existing users to switch off the faulty copy or reimport a known good file.
