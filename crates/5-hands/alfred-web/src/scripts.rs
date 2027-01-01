//! Небольшие скрипты для `Runtime.evaluate`. Данные хозяина подставляются только как
//! JSON-строки (`serde_json`), поэтому разорвать строку скрипта они не могут.

fn lit(s: &str) -> String {
    // Сериализация строки в JSON не может провалиться; запасной вариант — пустая строка.
    serde_json::to_string(s).unwrap_or_else(|_| "\"\"".into())
}

/// Адрес и заголовок текущей страницы: JSON `[url, title]`.
pub(crate) const SNAPSHOT: &str = "JSON.stringify([location.href, document.title])";

/// Адрес, заголовок и готовность документа: JSON `[url, title, readyState]`.
pub(crate) const READY: &str =
    "JSON.stringify([location.href, document.title, document.readyState])";

/// Скрипт чтения страницы: главный блок, без навигации, подвала, боковых блоков и скриптов.
pub(crate) fn extract(max_chars: usize) -> String {
    format!(
        r"(()=>{{
const MAX={max_chars};
const SKIP=new Set(['NAV','FOOTER','ASIDE','SCRIPT','STYLE','NOSCRIPT','TEMPLATE','SVG','IFRAME','CANVAS','SELECT','OPTION']);
const BLOCK=new Set(['P','DIV','LI','UL','OL','H1','H2','H3','H4','H5','H6','TR','BR','SECTION','ARTICLE','BLOCKQUOTE','PRE','TABLE','DT','DD','FIGCAPTION']);
const run=root=>{{
 const out=[];let len=0;
 const walk=n=>{{
  if(len>=MAX*2) return;
  if(n.nodeType===3){{const t=n.nodeValue;out.push(t);len+=t.length;return;}}
  if(n.nodeType!==1) return;
  if(SKIP.has(n.tagName.toUpperCase())) return;
  if(n.hidden||n.getAttribute('aria-hidden')==='true') return;
  const st=getComputedStyle(n);
  if(st.display==='none'||st.visibility==='hidden') return;
  const b=BLOCK.has(n.tagName);
  if(b) out.push('\n');
  for(let c=n.firstChild;c;c=c.nextSibling) walk(c);
  if(b) out.push('\n');
  else if(n.tagName==='TD'||n.tagName==='TH') out.push(' | ');
 }};
 walk(root);
 return out.join('').replace(/[ \t\u00a0\r\f\v]+/g,' ').replace(/ ?\n ?/g,'\n').replace(/\n{{3,}}/g,'\n\n').trim();
}};
let root=document.querySelector('main, article, [role=main]')||document.body;
let text=root?run(root):'';
if(!text&&root!==document.body&&document.body) text=run(document.body);
if(text.length>MAX) text=text.slice(0,MAX);
return JSON.stringify({{title:document.title,url:location.href,ready:document.readyState,text}});
}})()"
    )
}

/// Клик по видимому элементу с заданным текстом. Ответ: `ok`, `none`, `unsafe`, `disabled`,
/// `ambiguous:N`.
/// Совпала лишь часть подписи: не нажимает, отвечает `link:подпись` или `button:подпись`.
pub(crate) fn click_text(text: &str) -> String {
    format!(
        r"(()=>{{
const want={}.trim().toLowerCase();
if(!want) return 'none';
const vis=e=>{{const r=e.getBoundingClientRect();const s=getComputedStyle(e);return r.width>0&&r.height>0&&s.visibility!=='hidden'&&s.display!=='none';}};
const label=e=>((e.innerText||e.value||e.getAttribute('aria-label')||'')+'').replace(/\s+/g,' ').trim().toLowerCase();
const els=[...document.querySelectorAll('a[href],button,[role=button],[role=link],[role=menuitem],[role=tab],[role=checkbox],[role=switch],input[type=submit],input[type=button],summary')].filter(vis);
let m=els.filter(e=>label(e)===want);
const part=!m.length;
if(part) m=els.filter(e=>label(e).includes(want));
if(!m.length) return 'none';
// Пункт меню и ссылка внутри него это одно и то же место.
m=m.filter(e=>!m.some(x=>x!==e&&e.contains(x)));
// «Контакты» в шапке и в подвале ведут в одно место: выбирать не из чего.
if(m.length>1&&!m.every(e=>e.tagName==='A'&&e.href===m[0].href&&label(e)===label(m[0]))) return 'ambiguous:'+m.length;
const e=m[0];
if(e.closest(':disabled,[aria-disabled=true]')) return 'disabled';
if(e.hasAttribute('download')) return 'unsafe';
if(e.tagName==='A'&&!/^https?:/i.test(e.href)) return 'unsafe';
if(part) return (e.tagName==='A'&&e.getAttribute('role')!=='button'?'link:':'button:')+label(e);
e.click();
return 'ok';
}})()",
        lit(text)
    )
}

/// Что на странице нажимается: подписи, где есть `text`, а если таких нет, все видимые по разу.
/// Рядом с подписью стоит, куда ведёт ссылка (без запроса в адресе) или в чём лежит кнопка.
/// Ничего не нажимает. Ответ: JSON `[подошли ли, сколько всего, [подпись, …]]`; страница входа
/// отвечает пустым списком.
pub(crate) fn pressable(text: &str, most: usize) -> String {
    format!(
        r"(()=>{{
const want={}.trim().toLowerCase();
const vis=e=>{{const r=e.getBoundingClientRect();const s=getComputedStyle(e);return r.width>0&&r.height>0&&s.visibility!=='hidden'&&s.display!=='none';}};
if([...document.querySelectorAll('input[type=password]')].some(vis)) return '[false,0,[]]';
const flat=s=>((s||'')+'').replace(/\s+/g,' ').trim();
const label=e=>flat(e.innerText||e.value||e.getAttribute('aria-label'));
const els=[...document.querySelectorAll('a[href],button,[role=button],[role=link],[role=menuitem],[role=tab],[role=checkbox],[role=switch],input[type=submit],input[type=button],summary')].filter(e=>vis(e)&&label(e));
const low=e=>label(e).toLowerCase();
let m=els.filter(e=>low(e)===want);
if(!m.length) m=els.filter(e=>low(e).includes(want));
const found=want!==''&&m.length>0;
if(!found) m=els;
m=m.filter(e=>!m.some(x=>x!==e&&e.contains(x)));
const place=e=>{{
 if(e.tagName==='A'&&/^https?:/i.test(e.href)) return e.origin+e.pathname;
 const b=e.closest('li,tr,article,section,form,nav,header,footer');
 const t=b?flat(b.innerText):'';
 return t===label(e)?'':t.slice(0,60);
}};
const names=m.map(e=>{{const l=label(e).slice(0,80);const p=found?place(e):'';return p?l+' ('+p+')':l;}});
const all=[...new Set(names)];
return JSON.stringify([found,all.length,all.slice(0,{most})]);
}})()",
        lit(text)
    )
}

/// Ввод в поле по селектору или подписи (метка, подсказка, имя). Пароли и файлы не трогает.
/// Ответ: `ok`, `none`, `unsafe`, `ambiguous:N`, `unset` (поле осталось пустым: число или дата не
/// того вида).
pub(crate) fn type_into(target: &str, text: &str, submit: bool) -> String {
    format!(
        r"(()=>{{
const q={},val={},submit={submit};
const ok=e=>e&&(e.tagName==='TEXTAREA'||e.tagName==='SELECT'||(e.tagName==='INPUT'&&!['password','hidden','file','checkbox','radio','submit','button','image','reset'].includes((e.type||'').toLowerCase()))||e.isContentEditable);
let el=null;
try{{el=document.querySelector(q);}}catch(_){{}}
if(!el){{
 const w=q.trim().toLowerCase();
 const c=w?[...document.querySelectorAll('input,textarea,select')].filter(e=>ok(e)&&[e.getAttribute('aria-label'),e.placeholder,e.name,e.id,e.title,(e.labels&&e.labels[0]?e.labels[0].innerText:'')].some(x=>x&&x.toLowerCase().includes(w))):[];
 if(c.length>1) return 'ambiguous:'+c.length;
 el=c[0]||null;
}}
if(!el) return 'none';
if(!ok(el)) return 'unsafe';
el.focus();
if(el.tagName==='SELECT'){{
 const w=val.trim().toLowerCase();
 const os=[...el.options];
 let m=os.filter(o=>o.text.trim().toLowerCase()===w||o.value.toLowerCase()===w);
 if(!m.length) m=os.filter(o=>o.text.toLowerCase().includes(w));
 if(m.length!==1) return m.length?'ambiguous:'+m.length:'none';
 el.value=m[0].value;
}}
else if(el.isContentEditable){{el.textContent=val;}}
else{{
 const proto=el.tagName==='TEXTAREA'?HTMLTextAreaElement.prototype:HTMLInputElement.prototype;
 Object.getOwnPropertyDescriptor(proto,'value').set.call(el,val);
}}
el.dispatchEvent(new Event('input',{{bubbles:true}}));
el.dispatchEvent(new Event('change',{{bubbles:true}}));
if(val!==''&&!el.isContentEditable&&el.value==='') return 'unset';
if(submit){{
 if(el.form) el.form.requestSubmit();
 else el.dispatchEvent(new KeyboardEvent('keydown',{{key:'Enter',code:'Enter',keyCode:13,bubbles:true}}));
}}
return 'ok';
}})()",
        lit(target),
        lit(text)
    )
}

/// Поиск текста на странице: выделяет совпадение и прокручивает к нему; повтор того же запроса
/// идёт к следующему. Ответ: `none` или `ok:<номер>:<всего>`.
pub(crate) fn find_text(query: &str) -> String {
    format!(
        r"(()=>{{
const q={}.trim().toLowerCase();
if(!q) return 'none';
const hits=[];
const w=document.createTreeWalker(document.body||document.documentElement,NodeFilter.SHOW_TEXT,{{acceptNode:n=>{{
 const p=n.parentElement;
 if(!p||['SCRIPT','STYLE','NOSCRIPT','TEMPLATE'].includes(p.tagName)) return NodeFilter.FILTER_REJECT;
 const r=p.getBoundingClientRect();
 return r.width>0&&r.height>0?NodeFilter.FILTER_ACCEPT:NodeFilter.FILTER_REJECT;
}}}});
for(let n=w.nextNode();n&&hits.length<500;n=w.nextNode()){{
 const t=n.nodeValue.toLowerCase();
 for(let i=t.indexOf(q);i>=0&&hits.length<500;i=t.indexOf(q,i+q.length)) hits.push([n,i]);
}}
if(!hits.length) return 'none';
const st=window.__alfredFind;
const idx=st&&st.q===q?(st.i+1)%hits.length:0;
window.__alfredFind={{q,i:idx}};
const [node,at]=hits[idx];
const rg=document.createRange();
rg.setStart(node,at);rg.setEnd(node,at+q.length);
const sel=getSelection();sel.removeAllRanges();sel.addRange(rg);
node.parentElement.scrollIntoView({{block:'center',inline:'nearest'}});
return 'ok:'+(idx+1)+':'+hits.length;
}})()",
        lit(query)
    )
}

/// Нажать видимую ссылку на файл по тексту. Не http(s), исполняемые типы и пара «ссылка на покупку»
/// отклоняются; деньги и подтверждение решает защита выше. Ответ: `ok`, `none`, `unsafe`, `ambiguous:N`.
pub(crate) fn download_link(text: &str) -> String {
    format!(
        r"(()=>{{
const want={}.trim().toLowerCase();
if(!want) return 'none';
const vis=e=>{{const r=e.getBoundingClientRect();const s=getComputedStyle(e);return r.width>0&&r.height>0&&s.visibility!=='hidden'&&s.display!=='none';}};
const label=e=>((e.innerText||e.getAttribute('aria-label')||e.title||'')+'').replace(/\s+/g,' ').trim().toLowerCase();
const els=[...document.querySelectorAll('a[href]')].filter(vis);
let m=els.filter(e=>label(e)===want);
if(!m.length) m=els.filter(e=>label(e).includes(want));
if(!m.length) return 'none';
if(m.length>1) return 'ambiguous:'+m.length;
const e=m[0];
if(!/^https?:/i.test(e.href)) return 'unsafe';
if(/\.(exe|msi|bat|cmd|scr|ps1|vbs|js|jar|com|lnk|reg|dll)(\?|#|$)/i.test(new URL(e.href).pathname+'')) return 'unsafe';
e.click();
return 'ok';
}})()",
        lit(text)
    )
}

/// Результаты поиска одним вызовом (Google, `YouTube`, Яндекс, Bing, `DuckDuckGo`, иначе общий разбор):
/// заголовок-ссылка и самый большой предок, в котором ровно один заголовок, это один результат.
/// Так не нужны хрупкие классы поисковиков; точечно знаем только рекламу и `YouTube`.
/// Ответ: JSON `{u, r, i: [[заголовок, адрес, описание, тип], ...]}`, тип `web|video|news|ad`.
/// Читает не больше 60 заголовков и не трогает раскладку, кроме одного замера ссылок: ≤20 мс.
/// Число 24 здесь равно `serp::MAX_RAW`.
pub(crate) const SERP: &str = r#"(()=>{
const MAX=24,out=[],seen=new Set();
const done=()=>JSON.stringify({u:location.href,r:document.readyState,i:out});
try{
const H=location.hostname.toLowerCase();
const yt=/(^|\.)youtube\.com$/.test(H);
const core=(H.match(/(google|yandex|ya|bing|duckduckgo|youtube)/)||[])[1]||H;
const cl=s=>(s||'').replace(/\s+/g,' ').trim();
const AD='#tads,#tadsb,#bottomads,[data-text-ad],[data-ad-slot],.b_ad,.b_adTop,.b_adBottom,.result--ad,[data-testid=ad],[data-layout=ad],.serp-adv,.AdvProduct,.OrganicAdv,.Organic_withAdvLabel,ytd-ad-slot-renderer,ytd-promoted-sparkles-web-renderer,ytd-search-pyv-renderer,ytd-promoted-video-renderer';
const ADLBL='[aria-label=Ad],[aria-label=Ads],[aria-label=Sponsored],[aria-label="Реклама"],.ad-label,[data-testid=ad-label]';
const ADHREF=/(googleadservices|doubleclick|googlesyndication|yabs\.yandex|an\.yandex)\.|\/aclk\?|\/pagead\//;
const ADTXT=/^(реклама|sponsored|ad|ads)\s*(?:[·•:|]|$)/i;
const NEWS='[data-news-cluster-id],g-section-with-header,news-card,.news-card,.newscard,.b_news,[data-testid=news]';
const VIDEO=/(^|\.)(youtube\.com|youtu\.be|rutube\.ru|vimeo\.com|dailymotion\.com|vkvideo\.ru)$/;
const unwrap=h=>{try{
 const u=new URL(h,location.href),q=u.searchParams,n=u.hostname;
 if(/(^|\.)google\.[a-z.]+$/.test(n)&&u.pathname==='/url'){const t=q.get('q')||q.get('url');if(t)return t;}
 if(/(^|\.)duckduckgo\.com$/.test(n)&&u.pathname.startsWith('/l/')){const t=q.get('uddg');if(t)return t;}
 if(/(^|\.)bing\.com$/.test(n)&&u.pathname.startsWith('/ck/')){const t=q.get('u');if(t&&t.startsWith('a1'))return atob(t.slice(2).replace(/-/g,'+').replace(/_/g,'/'));}
 return u.href;}catch(_){return '';}};
// Описание без классов поисковика: самый длинный листовой текстовый блок рядом с заголовком,
// не сам заголовок и не ссылка; цепочка адресов короче 30 знаков и отсеивается.
const snip=(c,a,title)=>{
 let best='';const t0=title.slice(0,20);
 for(const e of [...c.querySelectorAll('div,span,p,em')].slice(0,80)){
  if(e.contains(a)||a.contains(e)||e.querySelector('div,p,h1,h2,h3,h4,[role=heading]')) continue;
  const t=cl(e.textContent);
  if(t.length>best.length&&t.length>=30&&t.length<=400&&!t.startsWith(t0)) best=t;
 }
 if(best) return best;
 const all=cl(c.textContent.slice(0,700));
 return all.startsWith(title)?all.slice(title.length).trim():all;
};
const add=(a,title,c,ytKind)=>{
 if(out.length>=MAX||!title) return;
 const raw=a.getAttribute('href')||'';
 const href=unwrap(raw);
 if(!/^https?:/i.test(href)) return;
 let u;try{u=new URL(href);}catch(_){return;}
 const host=u.hostname.toLowerCase();
 if(!yt&&(host===H||host.split('.').includes(core))) return;
 const key=u.origin+u.pathname+(yt?u.search:'');
 if(seen.has(key)) return;
 seen.add(key);
 let sn=snip(c,a,title);
 let kind='web';
 if(ytKind) kind=ytKind;
 else if(c.closest(AD)||a.closest(AD)||c.querySelector(ADLBL)||ADHREF.test(raw)||ADTXT.test(cl(c.textContent.slice(0,40)))) kind='ad';
 else if(c.closest(NEWS)) kind='news';
 else if(VIDEO.test(host)) kind='video';
 out.push([title.slice(0,160),href,sn.slice(0,220),kind]);
};
const root=document.querySelector('#rso,#search,#b_results,#links,[data-testid=mainline],.serp-list,#search-result,ytd-search,main,[role=main]')||document.body;
if(yt){
 for(const c of root.querySelectorAll('ytd-video-renderer,yt-lockup-view-model,ytd-reel-item-renderer')){
  const a=c.querySelector('a#video-title,a.yt-lockup-metadata-view-model__title,a[href^="/watch"],a[href^="/shorts/"]');
  if(!a) continue;
  const t=cl(a.title||(c.querySelector('#video-title')||a).textContent||a.getAttribute('aria-label'));
  const ch=c.querySelector('ytd-channel-name a,#channel-name a,.yt-content-metadata-view-model__metadata-text');
  const before=out.length;
  add(a,t,c,c.closest(AD)?'ad':'video');
  if(out.length>before&&ch) out[before][2]=cl(ch.textContent).slice(0,80);
 }
 if(!out.length){
  for(const a of root.querySelectorAll('a[href^="/watch?v="]')){
   const t=cl(a.title||a.getAttribute('aria-label')||a.textContent);
   if(t.length>3) add(a,t,a.parentElement||a,'video');
  }
 }
} else {
 const hs=[...root.querySelectorAll('h1,h2,h3,h4,[role=heading]')].slice(0,60);
 for(const h of hs){
  if(out.length>=MAX) break;
  if(h.closest('nav,header,footer,aside,[role=navigation],[role=banner],[role=complementary]')) continue;
  const a=h.closest('a[href]')||h.querySelector('a[href]');
  if(!a) continue;
  let c=a;
  for(let i=0;i<6&&c.parentElement&&c.parentElement!==root&&c.parentElement!==document.body;i++){
   const p=c.parentElement;
   if(p.querySelectorAll('h1,h2,h3,h4,[role=heading]').length>1) break;
   c=p;
  }
  add(a,cl(h.textContent),c,'');
 }
}
}catch(_){}
return done();
})()"#;

/// Общая часть скриптов карты: подпись элемента вычисляется одинаково при обходе и при проверке,
/// поэтому сверка «то ли это, что запомнили» точная. Значения полей не читаются никогда
/// (кроме надписи на кнопках `input[type=submit]`).
const LABEL_JS: &str = r"
const norm=s=>(s||'').replace(/[\u0000-\u001f\u007f]/g,' ').replace(/\s+/g,' ').trim().slice(0,60);
const lab=e=>{
 const t=(e.tagName||'').toLowerCase();
 let s=e.getAttribute('aria-label');
 if(!s){const id=e.getAttribute('aria-labelledby');if(id){const l=document.getElementById(id.split(' ')[0]);if(l)s=l.textContent;}}
 if(!s&&e.labels&&e.labels[0])s=e.labels[0].textContent;
 if(!s&&(t==='input'||t==='textarea'||t==='select')){
  const y=(e.type||'').toLowerCase();
  s=(['submit','button','reset'].includes(y)?e.value:'')||e.placeholder||e.getAttribute('name')||e.title;
 }
 if(!s)s=e.innerText||e.title||e.getAttribute('alt')||'';
 return norm(s);
};";

/// Обход страницы: один вызов собирает интерактивные элементы (роль, имя, селектор, ссылка, место,
/// видимость) в пределах числа элементов и бюджета времени. Ответ: JSON `{o,p,e,ms}`.
pub(crate) fn collect_map(max_elems: usize, budget_ms: u32) -> String {
    format!(
        r#"(()=>{{
const t0=performance.now(),MAX={max_elems},BUD={budget_ms}-5;{LABEL_JS}
const SEL='a[href],button,input,select,textarea,summary,[role=button],[role=link],[role=menuitem],[role=tab],[role=checkbox],[role=switch],[role=combobox],[role=textbox],[role=searchbox],[contenteditable=""],[contenteditable=true]';
const safe=/^[A-Za-z0-9 _.\-:#\u0400-\u04ff]{{1,60}}$/,idok=/^[A-Za-z][\w-]{{0,40}}$/;
const uniq=s=>{{try{{return document.querySelectorAll(s).length===1}}catch(_){{return false}}}};
const stable=id=>id&&idok.test(id)&&!/\d{{4}}/.test(id);
const sel=e=>{{
 const t=e.tagName.toLowerCase();
 if(stable(e.id)&&uniq('#'+e.id))return '#'+e.id;
 for(const a of ['data-testid','data-test','data-qa','data-test-id']){{const v=e.getAttribute(a);if(v&&safe.test(v)){{const s='['+a+'="'+v+'"]';if(uniq(s))return s;}}}}
 const al=e.getAttribute('aria-label');
 if(al&&safe.test(al)){{const s=t+'[aria-label="'+al+'"]';if(uniq(s))return s;}}
 const nm=e.getAttribute('name');
 if(nm&&/^[\w.\-]{{1,40}}$/.test(nm)){{const s=t+'[name="'+nm+'"]';if(uniq(s))return s;}}
 const parts=[];let n=e;
 for(let d=0;n&&n.nodeType===1&&d<4;d++,n=n.parentElement){{
  if(stable(n.id)){{parts.unshift('#'+n.id);break;}}
  let i=1;for(let p=n.previousElementSibling;p;p=p.previousElementSibling)if(p.tagName===n.tagName)i++;
  parts.unshift(n.tagName.toLowerCase()+':nth-of-type('+i+')');
 }}
 const s=parts.join('>');return s.length<=120&&uniq(s)?s:'';
}};
const pay=/\bcc-|card|карт|cvv|cvc|iban|passw|парол|otp|secret|\bpin\b|пин-код/i;
const role=e=>{{
 const r=(e.getAttribute('role')||'').toLowerCase(),t=e.tagName.toLowerCase();
 if(t==='input'||t==='textarea'){{
  const y=(e.type||'text').toLowerCase();
  if(y==='hidden')return '';
  if(y==='password'||pay.test([e.getAttribute('autocomplete'),e.name,e.id,e.placeholder,e.getAttribute('aria-label')].join(' ')))return 'secret';
  if(t==='input'){{
   if(['submit','button','reset','image'].includes(y))return 'button';
   if(y==='checkbox'||y==='radio'||y==='file')return y;
  }}
  return 'input';
 }}
 if(t==='select')return 'select';
 if(/^[a-z]{{3,12}}$/.test(r))return r;
 if(t==='a')return 'link';
 if(t==='button'||t==='summary')return 'button';
 return 'input';
}};
const G=[['nav','nav'],['navigation','nav'],['menu','menu'],['menubar','menu'],['header','head'],['banner','head'],['footer','foot'],['dialog','dlg'],['aside','side'],['main','main'],['form','form']];
const grp=e=>{{
 const c=e.closest('nav,[role=navigation],[role=menu],[role=menubar],header,[role=banner],footer,dialog,[role=dialog],aside,main,[role=main],form');
 if(!c)return '';
 const k=(c.getAttribute('role')||c.tagName).toLowerCase();
 const g=G.find(x=>x[0]===k);return g?g[1]:'';
}};
const nodes=document.querySelectorAll(SEL),out=[];
for(let i=0;i<nodes.length&&out.length<MAX;i++){{
 if(performance.now()-t0>BUD)break;
 const e=nodes[i],r=role(e);
 if(!r)continue;
 const b=e.getBoundingClientRect(),vis=b.width>0&&b.height>0?1:0,g=grp(e);
 if(!vis&&g!=='menu'&&g!=='nav')continue;
 if(r==='secret'){{out.push([r,'','','',g,vis]);continue;}}
 const name=lab(e);
 if(!name)continue;
 out.push([r,name,sel(e),r==='link'?(e.href||'').slice(0,200):'',g,vis]);
}}
return JSON.stringify({{o:location.origin,p:location.pathname+location.search,e:out,ms:Math.round(performance.now()-t0)}});
}})()"#
    )
}

/// Проверка на странице, что селектор из карты указывает на тот самый единственный видимый
/// элемент, который запомнили. Не подтвердилось: `none`, и работает живой поиск.
fn mapped_guard(sel: &str, name: &str) -> String {
    format!(
        r"{LABEL_JS}
let els;try{{els=document.querySelectorAll({})}}catch(_){{return 'none'}}
if(els.length!==1)return 'none';
const e=els[0];
if(lab(e)!=={})return 'none';
",
        lit(sel),
        lit(name)
    )
}

/// Нажать элемент по карте: один вызов с проверкой. Ответ как у `click_text`.
pub(crate) fn click_mapped(sel: &str, name: &str) -> String {
    format!(
        r"(()=>{{{}
const r=e.getBoundingClientRect(),s=getComputedStyle(e);
if(!(r.width>0&&r.height>0&&s.visibility!=='hidden'&&s.display!=='none'))return 'none';
if(e.closest(':disabled,[aria-disabled=true]'))return 'disabled';
if(e.hasAttribute('download'))return 'unsafe';
if(e.tagName==='A'&&!/^https?:/i.test(e.href))return 'unsafe';
e.click();
return 'ok';
}})()",
        mapped_guard(sel, name)
    )
}

/// Заполнить поле по карте: та же проверка, затем обычный ввод (пароли и файлы он не трогает).
pub(crate) fn fill_mapped(sel: &str, name: &str, value: &str) -> String {
    format!(
        "(()=>{{{}return {};}})()",
        mapped_guard(sel, name),
        type_into(sel, value, false)
    )
}

/// Прокрутка на 80 % окна или в край. Крутится страница, а если она целиком помещается в окно
/// (почта, админки), то самый большой прокручиваемый блок. Ответ: `ok` или `edge` (не сдвинулось).
pub(crate) fn scroll(dir: crate::controller::ScrollDir) -> String {
    use crate::controller::ScrollDir;
    let to = match dir {
        ScrollDir::Down => "e.scrollTop+Math.round(h*0.8)",
        ScrollDir::Up => "e.scrollTop-Math.round(h*0.8)",
        ScrollDir::Top => "0",
        ScrollDir::Bottom => "e.scrollHeight",
    };
    format!(
        r"(()=>{{
const page=document.scrollingElement||document.documentElement;
let e=page,h=window.innerHeight;
if(page.scrollHeight<=h+1){{
 let best=0;
 for(const x of document.querySelectorAll('body *')){{
  const area=x.clientHeight*x.clientWidth;
  if(area<=best||x.scrollHeight<=x.clientHeight+1) continue;
  const s=getComputedStyle(x);
  if(!/auto|scroll|overlay/.test(s.overflowY)||s.visibility==='hidden') continue;
  best=area;e=x;h=x.clientHeight;
 }}
}}
const was=e.scrollTop;
e.scrollTo({{top:{to},behavior:'instant'}});
return Math.abs(e.scrollTop-was)>=1?'ok':'edge';
}})()"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn user_data_is_embedded_as_json_literal() {
        let s = click_text("a\"); alert(1); (\"");
        assert!(s.contains(r#""a\"); alert(1); (\"""#));
        let t = type_into("q'\n", "x\"y", true);
        assert!(t.contains(r#""x\"y""#));
        assert!(t.contains("submit=true"));
    }

    #[test]
    fn find_and_download_embed_json_literals() {
        let f = find_text("a\"b");
        assert!(f.contains(r#""a\"b""#));
        assert!(f.contains("__alfredFind"));
        let d = download_link("x\"); evil(");
        assert!(d.contains(r#""x\"); evil(""#));
        assert!(d.contains("exe|msi"));
    }

    #[test]
    fn mapped_scripts_embed_json_and_verify_before_acting() {
        let c = click_mapped("#a\"]; evil(", "Имя\"");
        assert!(c.contains(r##""#a\"]; evil(""##) && c.contains("lab(e)!=="));
        let f = fill_mapped("#q", "Поиск", "x\"y");
        assert!(f.contains("lab(e)!==") && f.contains(r#""x\"y""#));
        let m = collect_map(150, 30);
        assert!(m.contains("MAX=150") && m.contains("BUD=30-5") && m.contains("'secret'"));
    }

    #[test]
    fn extract_embeds_limit() {
        assert!(extract(1234).contains("const MAX=1234;"));
    }
}
