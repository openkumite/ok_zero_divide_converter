'use strict';
const $=id=>document.getElementById(id);
const el=(tag,props={},...kids)=>{const e=Object.assign(document.createElement(tag),props);e.append(...kids);return e};
const time=s=>`${Math.floor(s/60)}:${String(Math.round(s%60)).padStart(2,'0')}`;
const TABS={fighters:'Fighters',arenas:'Arenas',other:'Other resources'};
const opts={wire:false,bones:false,sky:true,spin:false,speed:1};

// ---------- 3D ----------
const renderer=new THREE.WebGLRenderer({antialias:true});
renderer.setPixelRatio(Math.min(devicePixelRatio,2));
$('stage').prepend(renderer.domElement);
const scene=new THREE.Scene();scene.background=new THREE.Color(0x14171a);
const camera=new THREE.PerspectiveCamera(40,1,.05,600);
const orbit=new THREE.OrbitControls(camera,renderer.domElement);orbit.enableDamping=true;
scene.add(new THREE.AmbientLight(0xffffff,1.4));
for(const [x,y,z,i] of [[-1,1,1.2,2],[1,.6,.6,1.1],[0,.8,-1,.8]]){const l=new THREE.DirectionalLight(0xffffff,i);l.position.set(x,y,z);scene.add(l)}
let model,mixer,action,bones,token=0,paused=false,scrub,clock;
const pending={};
window.ZD_LOAD=(id,data)=>{pending[id]?.(data);delete pending[id]};
// Pages opened from disk may not fetch(), so each model arrives as a script.
function fetchModel(id){return new Promise((ok,fail)=>{
  pending[id]=ok;
  const s=el('script',{src:`viewer/${id}.js`,onload(){s.remove()},onerror(){s.remove();fail(new Error('missing viewer/'+id+'.js'))}});
  document.head.append(s)})}
function dispose(o){o.traverse(n=>{if(!n.isMesh)return;n.geometry.dispose();for(const m of [].concat(n.material)){m.map?.dispose();m.dispose()}})}
async function show(m,keep){
  const mine=++token;$('msg').textContent='Loading '+m.id+'…';
  try{
    const bin=atob(await fetchModel(m.id)),buf=new Uint8Array(bin.length);
    for(let i=0;i<bin.length;i++)buf[i]=bin.charCodeAt(i);
    const gltf=await new THREE.GLTFLoader().parseAsync(buf.buffer,'');
    if(mine!==token){dispose(gltf.scene);return}
    clear();
    model=gltf.scene;scene.add(model);mixer=new THREE.AnimationMixer(model);
    model.traverse(n=>{if(n.isMesh)n.frustumCulled=false});
    bones=new THREE.SkeletonHelper(model);scene.add(bones);
    apply();sidebar(m,gltf.animations);
    if(!keep){mixer.update(0);frame()}
    $('msg').textContent=`${m.triangles} triangles, ${(m.bytes/1048576).toFixed(1)} MB. Drag to rotate, wheel to zoom, right-drag to pan.`;
    document.body.dataset.ready=m.id;
  }catch(e){if(mine===token)$('msg').textContent='Could not load '+m.id+': '+e.message}
}
function clear(){if(model){mixer.stopAllAction();scene.remove(model,bones);dispose(model);bones.dispose();model=null}action=null;scrub=null}
function apply(){if(!model)return;
  model.traverse(n=>{if(n.isMesh)for(const m of [].concat(n.material))m.wireframe=opts.wire&&n.name!=='sky';if(n.name==='sky')n.visible=opts.sky});
  bones.visible=opts.bones;orbit.autoRotate=opts.spin}
function frame(){
  model.updateMatrixWorld(true);
  const box=new THREE.Box3();
  if(state.tab==='arenas')box.set(new THREE.Vector3(-10,0,-10),new THREE.Vector3(10,5,10));
  else model.traverse(n=>{if(n.isMesh){n.skeleton?.update();n.isSkinnedMesh?(n.computeBoundingBox(),box.union(n.boundingBox.clone().applyMatrix4(n.matrixWorld))):box.expandByObject(n)}});
  const c=box.getCenter(new THREE.Vector3()),r=box.getSize(new THREE.Vector3()).length()/2||1;
  orbit.target.copy(c);camera.position.copy(c).add(new THREE.Vector3(.35,.25,1).normalize().multiplyScalar(r/Math.sin(camera.fov*Math.PI/360)*(state.tab==='arenas'?.75:1)));
}
function play(clip){mixer.stopAllAction();action=mixer.clipAction(clip);action.play();paused=false;if(scrub){scrub.max=clip.duration;scrub.disabled=!clip.duration}}
const timer=new THREE.Timer();
renderer.setAnimationLoop(()=>{
  timer.update();
  const w=$('stage').clientWidth,h=$('stage').clientHeight;if(!w||!h)return;
  const size=renderer.getSize(new THREE.Vector2());
  if(size.x!==w||size.y!==h){renderer.setSize(w,h);camera.aspect=w/h;camera.updateProjectionMatrix()}
  if(mixer&&!paused)mixer.update(timer.getDelta()*opts.speed);
  if(scrub&&action&&!paused){scrub.value=action.time;clock.textContent=Math.round(action.time*30)+' / '+Math.round(action.getClip().duration*30)}
  orbit.update();renderer.render(scene,camera)});

function sidebar(m,clips){
  const side=$('side');side.replaceChildren();
  if(state.tab==='fighters'){
    const f=state.fighter,set=(f,i)=>{state.fighter=f;state.model=Math.min(i,f.models.length-1);show(f.models[state.model],true);hash()};
    side.append(el('h2',{textContent:'Costume'}),el('div',{className:'row'},...ZD.fighters.filter(x=>x.name===f.name).map(x=>{
      const b=el('button',{textContent:x.costume,onclick:()=>set(x,state.model)});b.setAttribute('aria-pressed',x===f);if(x===f)b.style.borderColor='var(--hot)';return b})));
    const sel=el('select',{onchange(){set(f,+sel.value)}},...f.models.map((x,i)=>el('option',{value:i,textContent:x.label})));
    sel.value=state.model;sel.setAttribute('aria-label','Model');side.append(sel);
  }
  for(const [k,t] of [['wire','Wireframe'],['bones','Skeleton'],['spin','Turntable'],['sky','Sky']]){
    if(k==='sky'&&state.tab!=='arenas'||k==='bones'&&state.tab!=='fighters')continue;
    side.append(el('label',{},el('input',{type:'checkbox',checked:opts[k],onchange(){opts[k]=this.checked;apply()}}),t))}
  side.append(el('div',{className:'row'},el('button',{textContent:'Reset view',onclick:frame}),el('button',{textContent:'Get GLB',onclick(){const a=el('a',{href:m.file,download:m.id+'.glb'});a.click()}})));
  if(!clips.length)return;
  const pause=el('button',{textContent:'Pause',onclick(){paused=!paused;pause.textContent=paused?'Play':'Pause'}});
  const speed=el('select',{onchange(){opts.speed=+speed.value}},...[.25,.5,1,2].map(v=>el('option',{value:v,textContent:v+'×'})));speed.value=opts.speed;speed.setAttribute('aria-label','Speed');
  clock=el('span');
  scrub=el('input',{type:'range',min:0,step:'any',value:0,oninput(){paused=true;pause.textContent='Play';action.time=+scrub.value;mixer.update(0);clock.textContent=Math.round(action.time*30)+' / '+Math.round(action.getClip().duration*30)}});scrub.setAttribute('aria-label','Animation time');
  side.append(el('h2',{textContent:`Animation (${clips.length})`}),el('div',{className:'row'},pause,speed),scrub,el('div',{},'Frame ',clock));
  const list=el('div',{id:'clips'});
  const start=(c,b)=>{for(const x of list.children)x.setAttribute('aria-current',x===b);play(c);pause.textContent='Pause'};
  for(const c of clips){const b=el('button',{className:'item',textContent:`${c.name.replace('_',' ')}  ·  ${Math.round(c.duration*30)+1}f`,onclick:()=>{state.clip=c.name;start(c,b);hash()}});list.append(b)}
  side.append(list);
  const i=Math.max(0,clips.findIndex(c=>c.name===state.clip));start(clips[i],list.children[i]);list.children[i].scrollIntoView({block:'nearest'});
}

// ---------- lists ----------
const state={tab:'fighters',fighter:null,model:0,clip:'',key:''};
function items(){
  if(state.tab==='fighters')return ZD.fighters.filter(f=>f.costume===1).map(f=>({key:f.name.toLowerCase(),text:f.name,open(){const c=state.fighter?.costume||1;state.fighter=ZD.fighters.find(x=>x.name===f.name&&x.costume===c);state.model=Math.min(state.model,state.fighter.models.length-1);show(state.fighter.models[state.model])}}));
  if(state.tab==='arenas')return ZD.arenas.map(a=>({key:a.id,text:a.label,open:()=>show(a)}));
  const groups=[...new Set(ZD.images.map(i=>i.group))];
  return [...groups.map(g=>({key:g,text:g,head:'Images',open:()=>pictures(g)})),
    {key:'music',text:`Music (${ZD.music.length})`,head:'Audio',open:()=>tracks(ZD.music,'Music')},
    ...[...new Set(ZD.sounds.map(s=>s.group))].map(g=>({key:g,text:g,head:'Audio',open:()=>tracks(ZD.sounds.filter(s=>s.group===g),g)})),
    ...ZD.models.map(m=>({key:m.id,text:m.label,head:'3D models',model:true,open:()=>show(m)}))];
}
function pictures(group){
  $('gallery').replaceChildren(el('h2',{textContent:group}),el('div',{className:'grid'},...ZD.images.filter(i=>i.group===group).map(i=>{
    const img=el('img',{loading:'lazy',src:i.files[0],alt:i.name}),link=el('a',{href:i.files[0],target:'_blank'},img),note=el('span',{textContent:`${i.width}×${i.height}`});
    const f=el('figure',{},link);
    if(i.files.length>1){const r=el('input',{type:'range',min:0,max:i.files.length-1,value:0,oninput(){img.src=link.href=i.files[r.value];note.textContent=`palette ${+r.value+1}/${i.files.length}`}});r.setAttribute('aria-label','Palette of '+i.name);f.append(r)}
    f.append(el('figcaption',{},el('span',{textContent:i.name}),note));return f})))}
function tracks(list,title){
  $('gallery').replaceChildren(el('h2',{textContent:title}),...list.map(t=>{
    const a=el('audio',{controls:true,preload:'none',src:t.file,onplay(){for(const x of document.querySelectorAll('audio'))if(x!==a)x.pause()}});
    return el('div',{className:'track'},el('span',{textContent:t.file.split('/')[1].split('.')[0]+'  ·  '+(t.seconds<60?t.seconds.toFixed(1)+' s':time(t.seconds))}),a)}))}
function hash(){history.replaceState(null,'','#'+[state.tab,state.key,state.tab==='fighters'?`${state.fighter.costume}.${state.model}.${state.clip}`:''].map(encodeURIComponent).join('/'))}
function open(key){
  const all=items(),it=all.find(i=>i.key===key)||all[0];state.key=it.key;
  const wide=state.tab==='other'&&!it.model;$('main').className=wide?'wide':'';
  if(wide){token++;clear()}else $('gallery').replaceChildren();
  let head='';$('list').replaceChildren(...all.flatMap(i=>{
    const b=el('button',{className:'item',textContent:i.text,onclick:()=>open(i.key)});b.setAttribute('aria-current',i===it);
    const h=i.head&&i.head!==head?[el('h2',{textContent:head=i.head})]:[];return [...h,b]}));
  it.open();hash();
  $('list').querySelector('[aria-current=true]').scrollIntoView({block:'nearest'})}
function tab(t,key){state.tab=t;for(const b of $('tabs').children)b.setAttribute('aria-selected',b.dataset.t===t);open(key)}
for(const t in TABS){const b=el('button',{textContent:TABS[t],onclick:()=>tab(t)});b.role='tab';b.dataset.t=t;$('tabs').append(b)}
const [t0,k0,x0]=location.hash.slice(1).split('/').map(decodeURIComponent);
if(x0){const [c,m,clip]=x0.split('.');state.fighter={costume:+c};state.model=+m;state.clip=clip}
tab(TABS[t0]?t0:'fighters',k0);
