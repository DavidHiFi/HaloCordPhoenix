const {mkdtempSync, realpathSync, writeFileSync} = require('node:fs');
const {tmpdir} = require('node:os');
const {join} = require('node:path');
const {execFileSync} = require('node:child_process');
if(process.argv.length !== 3) throw Error('Pass the root of a HaloCordPhoenix client checkout.');
const source = realpathSync(join(process.argv[2],'crates','themes'));
const scratch = mkdtempSync(join(tmpdir(),'hc-theme-test-'));
const manifest = join(scratch,'Cargo.toml');
const quote = value => JSON.stringify(value.replaceAll('\\','/'));
writeFileSync(manifest, [
  '[package]', 'name="check-themes"', 'version="0.1.0"', 'edition="2024"',
  '[[bin]]','name="native"','path='+quote(join(__dirname,'native.rs')),
  '[dependencies]','phoenix-themes={path='+quote(source)+'}', 'serde_json="1"', ''
].join('\n'));
execFileSync('cargo',['run','--quiet','--manifest-path',manifest,'--',
  realpathSync(join(__dirname,'..')),join(scratch,'test')],{stdio:'inherit',windowsHide:true});
