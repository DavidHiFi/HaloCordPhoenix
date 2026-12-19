const test = require('node:test');
const assert = require('node:assert/strict');
const {readFileSync} = require('node:fs');
const {join} = require('node:path');
const {theme,validate,filename,submission,contrast,readPalette} = require('../src/theme');
const rows = require('../palettes.json');
const build = require('../build.cjs');

test('every distributed file round-trips from CSS, issue draft and Windows line endings', () => {
  assert.ok(rows.length >= 56);
  for (const row of rows) {
    const file = filename(row[0]);
    const css = readFileSync(join(__dirname,'..','themes',file),'utf8');
    assert.equal(css,theme(row));
    assert.ok(css.match(/^  --/gm).length >= 760);
    assert.deepEqual(readPalette(theme(row,true)),row);
    assert.deepEqual(readPalette(css),row);
    assert.deepEqual(readPalette(css.replaceAll('\n','\r\n')),row);
    assert.doesNotMatch(css,/url\s*\(|@import|@font-face|https?:|expression\(/i);
    const url = new URL(submission(row));
    assert.equal(url.origin+url.pathname,'https://github.com/DavidHiFi/HaloCordPhoenix/issues/new');
    assert.equal(url.searchParams.get('title'),'Theme submission - '+row[0]);
    assert.deepEqual(readPalette(url.searchParams.get('body').split('\n\n')[1]),row);
    assert.match(url.searchParams.get('body'),/- \[ \] I have permission/);
  }
});
test('all foregrounds meet minimum contrast on every surface in both modes', () => {
  assert.equal(contrast('#ffffff','#000000'),21);
  const modes = new Set();
  for (const row of rows) {
    const {mode,min}=validate(row);
    modes.add(mode);
    assert.ok(min>=4.5);
    for(let i=1;i<=4;i++) for(let j=5;j<=8;j++) {
      const bad = row.slice();
      bad[j]=bad[i];
      assert.throws(()=>theme(bad));
      assert.throws(()=>submission(bad));
    }
  }
  assert.equal(modes.size,2);
});
test('reject malformed input, instructions in CSS, path characters, scripts and oversized data',()=>{
  const row=rows[0];
  for(const name of ['','x'.repeat(37),' a','a-','../test','..','a\nb','</script>','A*/','a:','?name','NUL/']) {
    assert.throws(()=>theme([name,...row.slice(1)]));
  }
  for(const value of [false,1,null,{},'#00ffee;','#fff','url(test)','var(--x)','#ff0000\n']) {
    assert.throws(()=>submission([row[0],value,...row.slice(2)]));
  }
  for(const source of ['x'.repeat(16385),'{}','[null]',null,'[]','["bad"]',theme(row)+'a{}',
    theme(row).replace(':root','@import "remote"; :root'),theme(row).replace('text-link','text-bad')]) {
    assert.throws(()=>readPalette(source));
  }
});
test('uniqueness, name collisions and deterministic releases',()=>{
  const a=rows[0], b=rows[1];
  assert.throws(()=>build([]));
  assert.throws(()=>build([a,['Renamed',...a.slice(1)]]),/Duplicate colours/);
  assert.throws(()=>build([['A-B',...a.slice(1)],['a  b',...b.slice(1)]]),/Duplicate file/);
  assert.deepEqual(build(rows),build(rows));
  const studio = build(rows).get('HaloCord Themes.html');
  assert.doesNotMatch(studio, /<script src|<link |\/\* PALETTES \*\/|\/\* THEME_ENGINE \*\//i);
});

test('desktop staging never overwrites and catches a stale index, missing or extra theme', t => {
  const desktop = require('./desktop.cjs');
  const fs = require('node:fs');
  const dir = fs.mkdtempSync(join(require('node:os').tmpdir(),'hc-pack-'));
  t.after(()=>fs.rmSync(dir,{recursive:true}));
  const out = join(dir,'community');
  desktop('--stage',out);
  const index = join(out,'index.rs');
  const original = readFileSync(index,'utf8');
  assert.equal(original.match(/include_str!/g).length,rows.length);
  fs.writeFileSync(index,'&[]');
  assert.throws(()=>desktop('--stage',out),{code:'EEXIST'});
  assert.throws(()=>desktop('--check',out),/differs index.rs/);
  fs.writeFileSync(index,original.replaceAll('\n','\r\n'));
  desktop('--check',out);
  fs.writeFileSync(join(out,'extra.theme.css'),'');
  assert.throws(()=>desktop('--check',out),/Unexpected entry/);
  fs.unlinkSync(join(out,'extra.theme.css'));
  fs.unlinkSync(join(out,filename(rows[0][0])));
  assert.throws(()=>desktop('--check',out),/Missing hc-/);
});
