//! Один скрипт, который снимает со страницы её устройство: навигацию, формы, таблицы, кнопки,
//! уведомления, окна и признаки платформы. Одинаков для любого сайта и любого браузера.
//!
//! Чего скрипт НЕ читает: значения полей (кроме режима учебной площадки), содержимое паролей,
//! файлов, платёжных и скрытых полей (у них остаётся только вид), куки, текст страницы целиком.
//! Всё, что он вернул, чужой текст: подписи годятся только для сопоставления со словами хозяина.

/// Начало скрипта: `globals` и `values` подставляются снаружи, остальное одинаково везде.
const HEAD: &str = r#"(()=>{try{
const N=80,G=__GLOBALS__,V=__VALUES__;
const T=(s,n=60)=>String(s||'').replace(/\s+/g,' ').trim().slice(0,n);
const vis=e=>{const r=e.getBoundingClientRect();if(r.width<1||r.height<1)return false;
 const s=getComputedStyle(e);return s.visibility!=='hidden'&&s.display!=='none'&&s.opacity!=='0'};
const grp=e=>e.closest('dialog,[role=dialog],[aria-modal=true]')?'dialog':
 e.closest('nav,[role=navigation]')?'nav':e.closest('header,[role=banner]')?'head':
 e.closest('aside,[role=complementary]')?'side':e.closest('footer,[role=contentinfo]')?'foot':'main';
const lab=e=>{let v=e.getAttribute('aria-label');if(v)return T(v);
 const by=e.getAttribute('aria-labelledby');
 if(by){const t=by.split(' ').map(i=>{const x=document.getElementById(i);return x?x.innerText:''}).join(' ');if(T(t))return T(t)}
 if(e.labels&&e.labels[0])return T(e.labels[0].innerText);
 const p=e.closest('label');if(p)return T(p.innerText);
 const t=e.tagName==='INPUT'&&/^(submit|button|reset)$/.test(e.type)?e.value:(/^(BUTTON|A|SUMMARY|OPTION|LABEL|H1|H2|H3)$/.test(e.tagName)||e.getAttribute('role')==='button'?e.innerText:'');
 return T(t)||T(e.placeholder)||T(e.title)||T(e.getAttribute('name'))};
const uniq=(q)=>{try{return document.querySelectorAll(q).length===1}catch(_){return false}};
const sel=e=>{if(e.id&&uniq('#'+CSS.escape(e.id)))return '#'+CSS.escape(e.id);
 const tid=e.getAttribute('data-testid')||e.getAttribute('data-test')||e.getAttribute('data-qa');
 if(tid){const q='[data-testid="'+tid+'"]';if(uniq(q))return q}
 const nm=e.getAttribute('name');if(nm){const q=e.tagName.toLowerCase()+'[name="'+nm+'"]';if(uniq(q))return q}
 const parts=[];let c=e;for(let i=0;c&&c.nodeType===1&&i<5;i++){
  let s=c.tagName.toLowerCase();if(c.id){parts.unshift(s+'#'+CSS.escape(c.id));break}
  const sib=[...c.parentNode.children].filter(x=>x.tagName===c.tagName);
  if(sib.length>1)s+=':nth-of-type('+(sib.indexOf(c)+1)+')';parts.unshift(s);c=c.parentElement}
 return parts.join('>')};
const loc=h=>{try{const u=new URL(h,location.href);
 if(u.origin!==location.origin)return 'ext:'+u.host;return u.pathname+u.search}catch(_){return ''}};
const out={url:location.pathname+location.search,host:location.host,origin:location.origin,vals:V,title:T(document.title,100)};
"#;

/// Тело скрипта: сбор элементов по видам.
const BODY: &str = r"
const g=document.querySelector('meta[name=generator]');out.gen=g?T(g.content,60):'';
out.scripts=[...new Set([...document.scripts].map(s=>s.src).filter(Boolean).map(s=>{try{const u=new URL(s);
 return u.host+u.pathname.split('/').slice(0,4).join('/')}catch(_){return ''}}))].slice(0,40);
out.globals=G.filter(n=>{try{return typeof window[n]!=='undefined'}catch(_){return false}});
out.body=[...document.body.classList].slice(0,20);
out.attrs=[...document.documentElement.attributes,...document.body.attributes].map(a=>a.name).concat(
 [...document.querySelectorAll('[data-wf-site],[data-tilda-project-id],[data-drupal-selector]')].slice(0,3).flatMap(e=>[...e.attributes].map(a=>a.name))).filter(n=>n.startsWith('data-')).slice(0,30);
out.links=[...document.querySelectorAll('link[href]')].map(l=>{try{const u=new URL(l.href);return u.host+u.pathname}catch(_){return ''}}).slice(0,30);
out.nav=[];const seen=new Set();
for(const a of document.querySelectorAll('a[href]')){if(out.nav.length>=N*2)break;if(!vis(a))continue;
 const h=loc(a.getAttribute('href')||'');if(!h||h.startsWith('javascript')||/^(mailto|tel):/.test(a.getAttribute('href')))continue;
 const n=lab(a);const k=h+'|'+n;if(seen.has(k))continue;seen.add(k);
 out.nav.push({n,h,g:grp(a),d:a.closest('li')?[...a.closest('li').parentElement.closest('li')?[1]:[]].length:0,
  cur:a.getAttribute('aria-current')?1:0})}
const formOf=new Map();const forms=[];
const fieldSel='input:not([type=hidden]):not([type=submit]):not([type=button]):not([type=image]):not([type=reset]),select,textarea,[contenteditable=true],[role=textbox],[role=combobox],[role=switch],[role=checkbox]';
for(const e of document.querySelectorAll(fieldSel)){if(!vis(e)&&e.type!=='checkbox'&&e.type!=='radio')continue;
 const f=e.closest('form')||document;let o=formOf.get(f);
 if(!o){if(forms.length>=12)continue;o={id:f===document?'':(f.id||f.getAttribute('name')||''),act:f===document?'':loc(f.getAttribute('action')||''),
  m:f===document?'':(f.method||'get'),g:grp(e),f:[],s:[]};formOf.set(f,o);forms.push(o)}
 if(o.f.length>=N)continue;
 const ty=(e.type||e.getAttribute('role')||(e.isContentEditable?'editor':e.tagName.toLowerCase())).toLowerCase();
 const ac=(e.getAttribute('autocomplete')||'').toLowerCase();
 const idn=((e.getAttribute('name')||'')+' '+(e.id||'')+' '+lab(e)).toLowerCase();
 const sens=/^(password|file|hidden)$/.test(ty)||/^cc-|password|one-time/.test(ac)||/(card|cvv|cvc|iban|\bpin\b|otp|passw|secret|token|\bssn\b|sms|пароль|карт|код из|реквизит|паспорт)/.test(idn)?1:0;
 const fld={n:lab(e),t:ty,s:sel(e),r:e.required||e.getAttribute('aria-required')==='true'?1:0,x:sens};
 if(e.tagName==='SELECT'){fld.o=[...e.options].slice(0,8).map(x=>T(x.text,30));fld.c=e.options.length}
 if(V&&!sens){if(ty==='checkbox'||ty==='radio'||ty==='switch')fld.v=e.checked||e.getAttribute('aria-checked')==='true'?'1':'0';
  else if(e.isContentEditable)fld.v=T(e.innerText,200);else fld.v=T(e.value,200)}
 fld.i=e.matches(':invalid')?1:0;o.f.push(fld)}
for(const f of formOf.keys()){if(f===document)continue;const o=formOf.get(f);
 for(const b of f.querySelectorAll('button:not([type=button]):not([type=reset]),input[type=submit],[role=button][type=submit]')){
  if(o.s.length>=8)break;if(!vis(b))continue;o.s.push({n:lab(b),s:sel(b)})}}
for(const ifr of document.querySelectorAll('iframe')){try{const d=ifr.contentDocument;
 if(d&&(d.designMode==='on'||(d.body&&d.body.isContentEditable))&&forms.length<12)
  forms.push({id:'',act:'',m:'',g:grp(ifr),f:[{n:lab(ifr)||'editor',t:'editor',s:sel(ifr),r:0,x:0,i:0}],s:[]})}catch(_){}}
out.forms=forms;
out.tables=[...document.querySelectorAll('table,[role=grid],[role=table]')].filter(vis).slice(0,8).map(t=>{
 const hs=[...t.querySelectorAll('th,[role=columnheader]')].slice(0,14).map(h=>T(h.innerText,30));
 const rows=Math.max(0,t.querySelectorAll('tbody tr,[role=row]').length-(t.querySelector('[role=columnheader]')?1:0));
 const acts=[...new Set([...t.querySelectorAll('tbody tr:nth-child(-n+2) a,tbody tr:nth-child(-n+2) button')].map(lab).filter(Boolean))].slice(0,8);
 return {h:hs,r:rows,a:acts,s:sel(t)}});
out.buttons=[];const bs=new Set();
for(const b of document.querySelectorAll('button,[role=button],input[type=button],input[type=submit],a.button,a.btn,a[class*=button]')){
 if(out.buttons.length>=N)break;if(!vis(b))continue;const n=lab(b);if(!n)continue;const k=n+'|'+grp(b);if(bs.has(k))continue;bs.add(k);
 out.buttons.push({n,s:sel(b),g:grp(b),d:b.disabled||b.getAttribute('aria-disabled')==='true'?1:0,
  h:b.tagName==='A'?loc(b.getAttribute('href')||''):''})}
const nk=(c,t)=>{
 if(/error|danger|invalid|fail|warning|ошиб|fehler/i.test(c)||
  /\b(error|failed|unable to|unsaved|not saved|(could|can|did|was)( ?not|n['’]t) (be )?(save|update|publish|create|add)\w*)\b|ошибк|не удал|не сохран|несохран|fehler/i.test(t))return 'err';
 if(/success|updated|saved|published/i.test(c))return 'ok';
 for(const s of t.split(/[.!?;]+\s+/)){
  if(/сохраняе|сохраняю|обновляе|(сохранени|обновлени)(?!.*(успеш|заверш|выполн))|\b(wird|werden)\b(?!.*nicht).*(gespeichert|aktualisiert)|\bspeichert\b|saving|updating|publishing|will be|будет|будут|last (saved|updated|published|change)|\bago\b|назад|последн/i.test(s))continue;
  if(/\b(invalid|cannot|is required|must|already)\b|n['’]t\b|неверн|обязательн|нельзя|уже (занят|есть|существ)|\bnicht\b|ungültig/i.test(s))return 'err';
  if(/success|updated|saved|published|\bdone\b|\bok\b|успеш|сохран[её]н(?!и)|сохранение (заверш|выполн)|сохранил|gespeichert/i.test(s))return 'ok'}
 return 'info'};
out.notices=[...document.querySelectorAll('[role=alert],[role=status],[aria-live=polite],[aria-live=assertive],.notice,.alert,.toast,.snackbar,.flash,.message,.updated,.error')].filter(vis).slice(0,6).map(e=>{
 const c=(e.className&&e.className.baseVal===undefined?e.className:'')+' '+(e.getAttribute('role')||'');
 const t=T(e.innerText,120);const k=nk(c,t);return {k,t}}).filter(x=>x.t);
out.dialogs=[...document.querySelectorAll('dialog[open],[role=dialog],[aria-modal=true]')].filter(vis).slice(0,3).map(d=>({
 n:lab(d)||T(d.querySelector('h1,h2,h3')?.innerText,60),b:[...d.querySelectorAll('button,[role=button]')].slice(0,6).map(lab).filter(Boolean)}));
out.busy=[...document.querySelectorAll('[aria-busy=true],.spinner,.loading,.loader,progress,[role=progressbar]')].filter(vis).length;
const pn=performance.getEntriesByType('navigation')[0];out.code=(pn&&pn.responseStatus)||0;out.born=Math.round(performance.timeOrigin);
out.count=document.querySelectorAll('*').length;
return JSON.stringify(out)}catch(e){return JSON.stringify({err:String(e).slice(0,80)})}})()";

/// Скрипт снимка. `globals` — имена глобальных переменных, о которых нужно знать есть ли они
/// (берутся из данных платформ), `values` — читать ли значения полей (только на учебной площадке).
#[must_use]
pub fn script(globals: &[&str], values: bool) -> String {
    let g = serde_json::to_string(globals).unwrap_or_else(|_| "[]".into());
    let mut s = String::with_capacity(HEAD.len() + BODY.len() + g.len());
    s.push_str(
        &HEAD
            .replace("__GLOBALS__", &g)
            .replace("__VALUES__", if values { "true" } else { "false" }),
    );
    s.push_str(BODY);
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn script_substitutes_and_stays_one_expression() {
        let s = script(&["Shopify", "wp"], true);
        assert!(s.contains("[\"Shopify\",\"wp\"]"));
        assert!(s.contains("V=true"));
        assert!(!s.contains("__GLOBALS__") && !s.contains("__VALUES__"));
        assert!(s.starts_with("(()=>{") && s.ends_with("})()"));
    }

    #[test]
    fn script_never_reads_value_of_sensitive_or_without_flag() {
        let s = script(&[], false);
        assert!(s.contains("V=false"));
        assert!(s.contains("if(V&&!sens)"));
    }
}
