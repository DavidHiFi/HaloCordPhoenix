const fields = ['Rail','Sidebar','Chat','Raised','Text','Muted','Accent','Danger'];
const validHex = value => typeof value === 'string' && /^#[0-9a-f]{6}$/i.test(value);
function luminance(hex) {
  const rgb = hex.slice(1).match(/../g).map(pair => parseInt(pair,16)/255)
    .map(x => x <= .04045 ? x/12.92 : ((x+.055)/1.055)**2.4);
  return .2126*rgb[0] + .7152*rgb[1] + .0722*rgb[2];
}
function contrast(a,b) {
  const x = luminance(a), y = luminance(b);
  return (Math.max(x,y)+.05)/(Math.min(x,y)+.05);
}
function validate(row) {
  if (!Array.isArray(row) || row.length !== 9 || !row.slice(1).every(validHex)) {
    throw Error('Use eight colours in #RRGGBB format.');
  }
  const [name,...colours] = row;
  if (typeof name !== 'string' || !/^[a-z0-9][a-z0-9 -]{0,35}$/i.test(name)
      || /[ -]$/.test(name)) throw Error('Use 1–36 letters, numbers, spaces or dashes. Start and end with a letter or number.');
  const dark = luminance(colours[4]) > luminance(colours[2]);
  let min = Infinity;
  for (let i=0;i<4;i++) for(let j=4;j<8;j++) {
    const ratio = contrast(colours[i],colours[j]);
    if (ratio < 4.5 || (luminance(colours[j]) > luminance(colours[i])) !== dark)
      throw Error(fields[j]+' on '+fields[i]+' needs '+(dark?'lighter':'darker')+' text. Contrast '+ratio.toFixed(2)+' / 4.50.');
    min = Math.min(min,ratio);
  }
  return {mode: dark?'dark':'light',min};
}
function filename(name) {
  return 'hc-'+name.toLowerCase().replace(/[ -]+/g,'-')+'.theme.css';
}
const roleGroups = typeof module !== 'undefined' ? require('./roles.json') : /* ROLES */ null;
function theme(row, legacy=false) {
  const {mode} = validate(row);
  const [name,rail,sidebar,chat,raised,text,muted,accent,danger] = row;
  const vars = {};
  function set(value, names) {
    for(const key of names.split(' ')) vars[key] = value;
  }
  if (!legacy) {
    // Match the full MochaCord role table, including opacity on overlays.
    const dark = mode === 'dark';
    const readable = options => options.find(c=>row.slice(1,5).every(bg=>contrast(bg,c)>=4.5)) || text;
    const colours = {
      '11111b':rail,'181825':sidebar,'1e1e2e':chat,'313244':raised,'45475a':muted,
      'cdd6f4':text,'7f849c':muted,'89b4fa':accent,'f38ba8':danger,
      'cba6f7':accent,'b4befe':text,'000000':'#000000',
      'a6e3a1':readable(dark?['#A6E3A1','#BFFAD0']:['#146343','#054324']),
      'f9e2af':readable(dark?['#F9E2AF','#FFEDC5']:['#845009','#553406'])
    };
    for(const [rgba,roles] of Object.entries(roleGroups)) {
      const value=colours[rgba.slice(0,6)];
      if (!value) throw Error('Unmapped colour role '+rgba);
      set(value+rgba.slice(6).toUpperCase(),roles);
    }
    set(raised,'background-surface-high chat-input-container-background channeltextarea-background');
    set(accent,'button-filled-brand-background');
    set(raised,'ui-border-color border-subtle border-faint border-normal app-border-frame');
  }
  set(rail,'bg-tertiary');
  set(sidebar,'bg-secondary');
  set(chat,'bg-primary');
  set(raised,'bg-elevated background-surface-higher background-surface-highest input-background-default');
  set(text,'text-normal text-strong header-primary icon-strong');
  set(muted,'text-muted header-secondary icon-muted input-placeholder-text-default');
  set(accent,'accent-color text-link focus-primary');
  set(danger,'text-danger icon-danger text-feedback-critical icon-feedback-critical');
  for(const state of ['default','hover','active']) {
    set(state === 'default' ? accent : text, 'control-primary-background-'+state);
    set(rail,'control-primary-text-'+state+' control-primary-icon-'+state);
    set(state === 'default' ? sidebar : raised,'control-secondary-background-'+state);
    set(text,'control-secondary-text-'+state+' control-secondary-icon-'+state);
  }
  set(rail,'button-filled-brand-text');
  set(text,'button-filled-brand-background-hover button-filled-brand-background-active');
  return ['/**',' * @name '+name,' * @mode '+mode,' * @version '+(legacy?'1.0.0':'1.1.0'),' */',':root {',
    ...Object.entries(vars).map(([key,value])=>'  --'+key+': '+value+';'),'}',''].join('\n');
}
// Read only our own output. Never insert imported CSS into the page.
function readPalette(source) {
  if (typeof source !== 'string' || source.length > 65536) throw Error('Use a studio theme up to 64 KB.');
  const css = source.replace(/\r\n/g,'\n').trim();
  if (css.startsWith('[')) {
    let row;
    try { row = JSON.parse(css); } catch { throw Error('Paste the full palette from the draft.'); }
    validate(row);
    return row;
  }
  const name = css.match(/^ \* @name (.+)$/m)?.[1];
  const keys = ['bg-tertiary','bg-secondary','bg-primary','bg-elevated',
    'text-normal','text-muted','accent-color','text-danger'];
  const row = [name,...keys.map(key => css.match(new RegExp('^  --'+key+': (#[a-fA-F0-9]{6});$','m'))?.[1])];
  if (!name || row.includes(undefined) || theme(row,css.includes(' * @version 1.0.0\n')).trim() !== css)
    throw Error('Choose an unmodified Theme studio file or paste a palette from a draft.');
  return row;
}
function submission(row) {
  validate(row);
  const body = 'Theme palette for review\n\n'+JSON.stringify(row)+'\n\nCredit and source (please complete before posting)\n\n- [ ] I have permission to share this palette under EUPL-1.2.';
  return 'https://github.com/DavidHiFi/HaloCordPhoenix/issues/new?title='+
    encodeURIComponent('Theme submission - '+row[0])+'&body='+encodeURIComponent(body);
}
if (typeof module !== 'undefined') module.exports = {theme,validate,filename,submission,contrast,readPalette};
