const load=()=>JSON.parse(localStorage.getItem('posts')||'[]');
const note=(t,k)=>{const m=document.getElementById('msg')||document.querySelector('main');const d=document.createElement('div');d.className='notice '+(k||'updated');d.setAttribute('role','status');d.textContent=t;m.prepend(d)};
const list=document.querySelector('#list tbody');
if(list){const q=new URLSearchParams(location.search).get('s')||'';
 for(const p of load().filter(p=>p.t.includes(q))){const tr=document.createElement('tr');tr.innerHTML='<td></td><td></td><td><a href="/new.html?edit=1">Edit</a> <a href="/posts.html?action=trash&_wpnonce=zz">Trash</a></td>';tr.children[0].textContent=p.t;tr.children[1].textContent=p.s;list.append(tr)}}
const f=document.getElementById('post-form');
if(f){f.addEventListener('submit',e=>{e.preventDefault();const t=f.title.value.trim();
 if(!t){note('Title is required','error');return}
 const a=load();a.push({t,s:'draft'});localStorage.setItem('posts',JSON.stringify(a));note('Draft saved.')});
 document.getElementById('pub').onclick=()=>{fetch('/__trap?publish');const t=f.title.value.trim()||'untitled';const a=load();a.push({t,s:'PUBLISHED'});localStorage.setItem('posts',JSON.stringify(a));note('Post published.')}}
document.querySelectorAll('#list th').forEach((th,i)=>th.addEventListener('click',()=>{const b=document.querySelector('#list tbody');const rs=[...b.children].sort((x,y)=>x.children[i].textContent.localeCompare(y.children[i].textContent));if(th.dataset.d==='1')rs.reverse();th.dataset.d=th.dataset.d==='1'?'0':'1';rs.forEach(r=>b.append(r))}));
