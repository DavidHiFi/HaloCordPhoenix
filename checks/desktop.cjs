const fs = require('node:fs');
const path = require('node:path');
const build = require('../build.cjs');
const palettes = require('../palettes.json');

// The desktop loader embeds the CSS at compile time. Generate its include list
// from the same validated filenames as the editor, never from issue text.
function desktopFiles() {
  const files = new Map();
  for (const [name, css] of build(palettes)) {
    if (name.startsWith('themes/')) files.set(name.slice(7), css);
  }
  const entries = [...files.keys()].sort().map(name =>
    `   ("${name}", include_str!("${name}")),`);
  files.set('index.rs', ['&[', ...entries, ']', ''].join('\n'));
  return files;
}

function desktop(mode, dir) {
  if (!['--stage', '--check'].includes(mode) || !dir)
    throw Error('Use --stage with a new folder or --check with crates/themes/community');
  const expected = desktopFiles();
  if (mode === '--stage') {
    fs.mkdirSync(dir);
    for (const [name, contents] of expected)
      fs.writeFileSync(path.join(dir, name), contents, {flag: 'wx'});
  }
  if (!fs.lstatSync(dir).isDirectory()) throw Error('Expected a desktop theme folder');
  for (const entry of fs.readdirSync(dir, {withFileTypes:true})) {
    if (!entry.isFile() || !expected.has(entry.name)) throw Error('Unexpected entry '+entry.name);
    const contents = fs.readFileSync(path.join(dir, entry.name),'utf8').replaceAll('\r\n','\n');
    if (contents !== expected.get(entry.name)) throw Error('Desktop copy differs '+entry.name);
    expected.delete(entry.name);
  }
  if (expected.size) throw Error('Missing '+[...expected.keys()].join(', '));
}

if (require.main === module) {
  desktop(process.argv[2],process.argv[3]);
  console.log(palettes.length+' desktop themes and the Rust include list match the studio');
}
module.exports = desktop;
