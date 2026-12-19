const fs = require('node:fs');
const path = require('node:path');
const {theme, filename, validate} = require('./src/theme');
const rows = require('./palettes.json');

function build(palettes) {
  if (!Array.isArray(palettes) || !palettes.length) throw Error('Missing palettes');
  const files = new Map(), seen = new Set();
  for (const row of palettes) {
    validate(row);
    const file = 'themes/'+filename(row[0]);
    if (files.has(file)) throw Error('Duplicate file '+file);
    const colours = row.slice(1).join('').toUpperCase();
    if (seen.has(colours)) throw Error('Duplicate colours for '+row[0]);
    seen.add(colours);
    files.set(file, theme(row));
  }
  const read = name => fs.readFileSync(path.join(__dirname,'src',name),'utf8').replace(/\r\n/g,'\n');
  const html = read('studio.html')
    .replace('BRAND_PNG',()=>fs.readFileSync(path.join(__dirname,'src','halocord.png')).toString('base64'))
    .replace('/* THEME_ENGINE */',()=>read('theme.js'))
    .replace('/* ROLES */ null',()=>JSON.stringify(require('./src/roles.json')).replace(/</g,'\\u003c'))
    .replace('/* PALETTES */',()=>JSON.stringify(palettes).replace(/</g,'\\u003c'));
  files.set('HaloCord Themes.html',html);
  return files;
}
if (require.main === module) {
  const check = process.argv.includes('--check');
  const files = build(rows);
  const dir = path.join(__dirname,'themes');
  if (!check) fs.mkdirSync(dir,{recursive:true});
  if (fs.lstatSync(dir).isSymbolicLink()) throw Error('Unexpected link to themes directory');
  for (const entry of fs.readdirSync(dir,{withFileTypes:true})) {
    if (!entry.isFile() || !files.has('themes/'+entry.name)) throw Error('Unexpected file '+entry.name);
  }
  for (const [name,content] of files) {
    const file = path.join(__dirname,name);
    const stat = fs.lstatSync(file,{throwIfNoEntry:false});
    if (stat && !stat.isFile()) throw Error('Unexpected link or directory '+name);
    if (check) {
      if (fs.readFileSync(file,'utf8') !== content) throw Error('Rebuild '+name);
    } else fs.writeFileSync(file,content);
  }
  console.log(rows.length+' palettes and studio '+(check?'verified':'built'));
}
module.exports = build;
