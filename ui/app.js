'use strict';
const $=id=>document.getElementById(id);
const all=sel=>[...document.querySelectorAll(sel)];
const {invoke,convertFileSrc}=window.__TAURI__.core;
const win=window.__TAURI__.window.getCurrentWindow();
const esc=t=>String(t).replace(/[&<>"']/g,c=>({'&':'&amp;','<':'&lt;','>':'&gt;','"':'&quot;',"'":'&#39;'}[c]));
const base=p=>p.split(/[\\/]/).pop();
const num=id=>Number($(id).value);
const click=(id,fn)=>$(id).onclick=fn;
const btn=(symbol,title,attr)=>'<button class="icon" title="'+title+'" aria-label="'+title+'" '+attr+'>'+icon(symbol)+'</button>';
let timer;
function toast(msg){
  if(!msg)return;
  const el=$('toast'),parent=document.querySelector('dialog[open]')||document.body;
  parent.append(el); el.textContent=String(msg);el.hidden=false;
  clearTimeout(timer); timer=setTimeout(()=>el.hidden=true,4300)
}
window.addEventListener('unhandledrejection',e=>{toast(e.reason);console.error(e.reason)});
const modes={t2va:'文生视频',fl2va:'关键帧',ref2va:'参考素材'};
const labels={image:'图片',last:'尾帧',audio:'音频',video:'视频',lora:'LoRA'};
const defaults={width:832,height:480,frames:124,steps:50,seed:'',rough:0,kv:6144,ram:'',vram:'',gpu:'',image_edge:2048,video_edge:768};
const output=createExports();
const tuning=createExtensions();
const hardware=createMonitor();
let mode='t2va',sources={t2va:[],fl2va:[],ref2va:[]},loras=[];
let state={jobs:[],paths:{},paused:false},selected=0,viewing=0,viewKey='',warned='',library=false;
const presets=[
  ['16:9',[[640,352],[832,480],[1280,736],[1920,1088]]],
  ['9:16',[[352,640],[480,832],[736,1280],[1088,1920]]],
  ['1:1',[[384,384],[640,640],[1024,1024],[1280,1280]]],
  ['4:3',[[512,384],[768,576],[1024,768],[1536,1152]]],
  ['3:4',[[384,512],[576,768],[768,1024],[1152,1536]]]
];
const quality=['轻量','标准','高清','超清'];
let ratio=0;
function frameTotal(s){
  let count=s.mode==='fl2va'?s.assets.filter(a=>['image','last'].includes(a.kind)).length:0;
  return (s.frames-1)*Math.max(1,count-1)+1;
}
function updateSize(){
  const w=num('width'),h=num('height');
  ratio=presets.findIndex(p=>p[1].some(([a,b])=>a===w&&b===h));
  $('ratios').innerHTML=presets.map(([name],i)=>{
    const [x,y]=name.split(':').map(Number);
    return '<button class="'+(ratio===i?'selected':'')+'" data-ratio="'+i+'"><i style="--w:'+18*x/Math.max(x,y)+'px;--h:'+15*y/Math.max(x,y)+'px"></i>'+name+'</button>'
  }).join('');
  const sizes=presets[ratio<0?0:ratio][1];
  $('size').innerHTML=sizes.map(([a,b],i)=>'<option value="'+i+'">'+quality[i]+'</option>').join('')+'<option value="-1">自定义</option>';
  $('size').value=sizes.findIndex(([a,b])=>a===w&&b===h);
  duration();
}
function setSize([w,h]){$('width').value=w;$('height').value=h;updateSize()}
$('ratios').onclick=e=>{
  const b=e.target.closest('button');if(!b)return;
  const q=num('size');setSize(presets[b.dataset.ratio][1][q<0?1:q]);
};
$('size').onchange=()=>{
  if(num('size')<0){$('width').focus();$('width').select();return}
  setSize(presets[ratio<0?0:ratio][1][num('size')])
};
$('width').oninput=$('height').oninput=updateSize;
click('flip',()=>setSize([num('height'),num('width')]));
function duration(){
  const f=num('frames'), total=frameTotal({mode,assets:sources[mode],frames:f});
  $('frames').style.setProperty('--val',(f-22)/(Number($('frames').max)-22)*100+'%');
  $('durationLabel').textContent=f===total?'时长':'每段时长';
  $('frameCount').textContent=f+' 帧';
  $('seconds').textContent=(f/24).toFixed(2)+' 秒';
  if(!viewing){
    $('dimensions').textContent=outputDimensions({...tuning.current(),...output.settings()}).join(' × ');
    $('time').textContent=(total/24).toFixed(2)+' s   /   '+output.fps(output.settings())+' FPS';
  }
}
$('frames').oninput=duration;
function count(){$('count').textContent=$('prompt').value.length+' / 8000'}
$('prompt').oninput=count;
click('resetPrompt',()=>{$('prompt').value='';count();$('prompt').focus()});
const randomSeed=()=>crypto.getRandomValues(new Uint32Array(1))[0];
click('random',()=>$('seed').value=randomSeed());
function loadParams(s){
  output.load(s.format?s:output.initial);
  for(const k in defaults)$(k).value=((k==='gpu'&&s[k]===-1)||(['steps','ram','vram'].includes(k)&&s[k]===0))?'':s[k];
  tuning.load(s.extensions);
  $('live').checked=s.live??true; $('memory').textContent=''; updateAdvanced();updateSize();
}
const advancedKeys=['gpu','rough','ram','vram','kv','image_edge','video_edge'];
let previousAdvanced=null,estimateRevision=0;
function updateAdvanced(){
  const gpu=$('gpu').disabled?'自动':$('gpu').value||'自动',rough=$('rough').disabled?'默认':$('rough').selectedOptions[0].textContent.split(' · ')[1];
  const ext=tuning.read(), features=describeExtensions(ext);
  const text='GPU '+gpu+' · '+(features?(ext.upscale?'3D 超分':'增强'):(loras.length?loras.length+' LoRA':rough));
  $('advancedText').textContent=text;
  $('advancedButton').title=features||text;
}
function clearEstimate(){
  estimateRevision++;
  $('memory').textContent='';
}
click('advancedButton',()=>{
  previousAdvanced={fields:advancedKeys.map(k=>$(k).value),live:$('live').checked,loras:structuredClone(loras),extensions:tuning.read()};
  tuning.open();
  clearEstimate();
  $('advanced').showModal();
});
$('advanced').oninput=clearEstimate;
$('advanced').onclose=()=>{
  if($('advanced').open||!previousAdvanced)return;
  advancedKeys.forEach((k,i)=>$(k).value=previousAdvanced.fields[i]);
  $('live').checked=previousAdvanced.live;
  tuning.load(previousAdvanced.extensions);
  loras=previousAdvanced.loras;
  previousAdvanced=null;
  clearEstimate(); renderAssets();
};
click('applyAdvanced',()=>{
  if(!tuning.validate())return;
  previousAdvanced=null;
  updateAdvanced();duration();$('advanced').close();
});
click('reset',()=>loadParams(defaults));
function spec(){
  const obj={...output.settings(),mode,prompt:$('prompt').value.trim(),assets:[...sources[mode],...loras],live:!$('live').disabled&&$('live').checked,extensions:tuning.read()};
  if(document.querySelector('[data-mode="'+mode+'"]').disabled)throw Error('当前引擎不支持所选模式');
  for(const key in defaults){
    let el=$(key);
    if(el.disabled){obj[key]=key==='gpu'?-1:key==='steps'?0:Number(defaults[key]);continue}
    if(!el.checkValidity()||(!el.value&&['width','height','kv','video_edge','image_edge'].includes(key))){
      if(advancedKeys.includes(key)&&!$('advanced').open)$('advancedButton').click();
      el.focus();throw Error(el.validationMessage||'请补全参数');
    }
    obj[key]=num(key);
  }
  if(!$('seed').value)obj.seed=randomSeed();
  if(!$('gpu').value)obj.gpu=-1;
  if(!obj.prompt){$('prompt').focus();throw Error('请输入提示词')}
  return obj;
}
function setMode(newMode){
  mode=newMode;
  all('[data-mode]').forEach(b=>b.classList.toggle('selected',b.dataset.mode===mode));
  all('.refOnly').forEach(l=>l.hidden=mode!=='ref2va');
  $('memory').textContent=''; renderAssets()
}
all('[data-mode]').forEach(b=>b.onclick=()=>setMode(b.dataset.mode));
function assetRow(a,i,tag,embedded=''){
  const prefix=labels[a.kind];
  const media=['image','last'].includes(a.kind)?'<img src="'+esc(convertFileSrc(a.path))+'">':icon(a.kind==='audio'?'music':a.kind==='video'?'video':'sliders');
  const extra=a.kind==='lora'?'<input type="number" aria-label="LoRA 强度" step="0.05" value="'+Number(a.scale)+'" data-scale="'+i+'">':tag?'<button class="tag" title="插入提示词" data-tag="'+esc(tag)+'">'+esc(tag)+'</button>':'';
  const track=embedded?'<button class="tag" title="插入视频音轨" data-tag="'+esc(embedded)+'">'+esc(embedded)+'</button>':'';
  return '<div class="media">'+media+'<span class="clip" title="'+esc(a.path)+'">'+esc(base(a.path))+'</span>'+extra+track+btn('x','移除'+prefix,'data-del="'+i+'"')+'</div>'
}
function renderAssets(){
  const list=sources[mode];
  const add=(kind,text)=>'<button class="sub" data-kind="'+kind+'">'+icon('plus')+text+'</button>';
  let html='';
  if(mode==='fl2va'){
    const first=list.findIndex(a=>a.kind==='image'),last=list.findIndex(a=>a.kind==='last');
    const slot=(i,kind,text)=>'<div class="slot"><button data-kind="'+kind+'">'+(i>=0?'<img alt="" src="'+esc(convertFileSrc(list[i].path))+'"><small>'+text+'</small>':icon('plus')+text)+'</button>'+(i>=0?btn('x','移除'+text,'data-del="'+i+'"'):'')+'</div>';
    html='<div class="slotbox">'+slot(first,'image','首帧')+slot(last,'last','尾帧')+'</div>';
    list.forEach((a,i)=>{if(i!==first&&i!==last)html+=assetRow(a,i,a.kind==='audio'?'<Audio 1>':'')});
    html+='<div class="adds">'+(first>=0&&last>=0?add('middle','中间帧'):'')+(!list.some(a=>a.kind==='audio')?add('audio','参考音频'):'')+'</div>';
  }else if(mode==='ref2va'){
    const counts={image:0,audio:0,video:0},tokens={image:'Picture',audio:'Audio',video:'Video'};
    list.forEach((a,i)=>{
      const tag='<'+tokens[a.kind]+' '+(++counts[a.kind])+'>';
      html+=assetRow(a,i,tag,a.kind==='video'&&a.embedded?'<Audio '+(++counts.audio)+'>':'')
    });
    html+='<div class="adds">'+['image','video','audio'].map(k=>add(k,labels[k])).join('')+'</div>'
  }
  $('assets').innerHTML=html;
  $('loras').innerHTML=loras.map((a,i)=>assetRow(a,i,'')).join('');
  tuning.inputs();
  duration();
}
async function choose(kind){
  const dest=mode, type=kind==='middle'?'image':kind;
  const draft=previousAdvanced;
  const paths=await invoke('pick',{kind:type,multiple:dest==='ref2va'||kind==='middle'||kind==='lora'});
  if(type==='lora'){
    if(!draft||draft!==previousAdvanced||!$('advanced').open)return;
    clearEstimate()
  }
  for(const [path,embedded] of paths){
    const a={kind:type,path,scale:1,embedded};
    if(type==='lora'){loras.push(a);continue}
    const list=sources[dest];
    if(dest==='fl2va'){
      if(kind==='middle'){list.splice(list.findIndex(x=>x.kind==='last'),0,a);continue}
      const old=list.findIndex(x=>x.kind===type);
      if(old>=0)list[old]=a;
      else if(type==='image')list.unshift(a);
      else list.push(a)
    }else{
      if(list.filter(x=>x.kind===type).length>=(type==='image'?9:3)){toast(labels[type]+'数量已达上限');break}
      list.push(a);
    }
  }
  renderAssets()
}
click('lora',()=>choose('lora'));
for(const id of ['assets','loras'])$(id).onclick=e=>{
  const b=e.target.closest('button');if(!b)return;
  const d=b.dataset;
  if(d.kind)return choose(d.kind);
  if(d.tag){const p=$('prompt');p.setRangeText(d.tag+' ',p.selectionStart,p.selectionEnd,'end');p.focus();count();return}
  if(d.del!==undefined){(id==='assets'?sources[mode]:loras).splice(Number(d.del),1);clearEstimate();renderAssets()}
};
$('loras').oninput=e=>{if(e.target.dataset.scale!==undefined)loras[Number(e.target.dataset.scale)].scale=Number(e.target.value)};
click('estimate',async()=>{
  if(!tuning.validate())return;
  const revision=++estimateRevision;
  const s=spec();$('estimate').dataset.busy='1';$('estimate').disabled=true;$('memory').textContent='正在估算…';
  try{const p=await invoke('estimate',{spec:s});if(revision===estimateRevision)$('memory').textContent=p.peak.replace('VRAM','显存').replace('RAM','内存')}
  catch(e){if(revision===estimateRevision)$('memory').textContent=String(e)}
  finally{delete $('estimate').dataset.busy;$('estimate').disabled=!tuning.supports('--estimate-memory')}
});
async function edit(s){
  $('prompt').value=s.prompt;count();
  loras=structuredClone(s.assets.filter(a=>a.kind==='lora'));
  sources[s.mode]=structuredClone(s.assets.filter(a=>a.kind!=='lora'));
  setMode(s.mode); loadParams(s);tab(false);document.querySelector('.scroll').scrollTop=0;
}
function tab(g){
  library=g;
  $('gallery').classList.toggle('selected',g);$('create').classList.toggle('selected',!g);
  document.querySelector('main').hidden=g;$('library').hidden=!g;
  if(g){$('player').pause();cards()}
}
click('create',()=>tab(false));click('gallery',()=>tab(true));
click('generate',async()=>{
  const s=spec();
  $('generate').dataset.busy='1';$('generate').disabled=true;
  try{
    await invoke('add',{spec:s}); selected=0;
    await refresh();document.querySelector('#jobs').scrollTop=0;
  }finally{delete $('generate').dataset.busy;$('generate').disabled=!tuning.detected()}
});
document.addEventListener('keydown',e=>{
  if(e.key==='Enter'&&(e.ctrlKey||e.metaKey)&&!library&&!document.querySelector('dialog[open]')){
    e.preventDefault();$('generate').click()
  }
});
const statusName={queued:'等待中',stopping:'停止中',running:'生成中',done:'已完成',cancelled:'已取消',failed:'失败'};
const active=j=>['queued','running','stopping'].includes(j.status);
const running=j=>j.status==='running'||j.status==='stopping';
const durationText=s=>(frameTotal(s)/24).toFixed(2)+' s';
const empty=(glyph,msg)=>'<div class="empty">'+icon(glyph)+msg+'</div>';
const jobFor=id=>state.jobs.find(j=>j.id===id);
const control=(symbol,title,op)=>btn(symbol,title,'data-op="'+op+'"');
function thumb(j){
  return '<button class="thumb" data-op="'+(j.status==='done'?'play':running(j)?'follow':'details')+'">'+icon(j.status==='done'?'play':j.status==='queued'?'clock':'video')+'</button>'
}
const urls=new Map();
async function assetURL(j,frame=false){
  if(!frame&&urls.has(j.id))return urls.get(j.id);
  const path=await invoke('media',{id:j.id,frame});
  const url=convertFileSrc(path);
  if(!frame)urls.set(j.id,url);
  return url
}
const thumbs=new IntersectionObserver(entries=>entries.forEach(async entry=>{
  if(!entry.isIntersecting)return;
  const node=entry.target;thumbs.unobserve(node);
  const job=jobFor(+node.closest('[data-id]').dataset.id);
  if(!job||job.status!=='done')return;
  try{
    const media=document.createElement('video');media.muted=true;media.preload='metadata';
    media.src=await assetURL(job);if(node.isConnected)node.prepend(media);
  }catch{}
}));
function cards(){
  const q=$('search').value.trim().toLowerCase();
  const done=state.jobs.filter(j=>j.status==='done');
  $('total').textContent=done.length;
  $('cards').innerHTML=done.filter(j=>j.spec.prompt.toLowerCase().includes(q)).map(j=>
    '<article class="card" data-id="'+j.id+'">'+thumb(j)+'<span class="clip">'+esc(j.spec.prompt)+'</span><div class="exportMeta">'+esc(output.result(j))+'</div><div class="row"><small>'+outputDimensions(j.spec,j.source_size).join(' × ')+' · '+durationText(j.spec)+'</small>'+control('export','重新导出','export')+control('edit','复用参数','edit')+control('log','任务详情','details')+control('folder','打开目录','folder')+control('x','移除记录，保留视频','remove')+'</div></article>'
  ).join('')||empty('gallery',q?'没有匹配的作品':'暂无作品');
  all('.card .thumb').forEach(el=>thumbs.observe(el))
}
$('search').oninput=cards;
const hasSteps=p=>p.total&&['去噪','草稿','滑窗','滑窗平均','滑窗细化','音视频解码'].includes(p.stage);
function stageLabel(j){
  const p=j.progress;
  if(j.status!=='running')return statusName[j.status];
  if(j.encoded!=null)return p.stage+' '+j.encoded+'%';
  return (p.segment?'第 '+p.segment+' 段 · ':'')+p.stage+(hasSteps(p)?' '+p.step+'/'+p.total:'')
}
function jobRow(j){
  const s=j.spec,done=j.status==='done';
  const canRetry=s.frames<=Number($('frames').max)&&(!s.extensions?.window||supportedWindow(s.extensions.window));
  const controls=(active(j)?control('stop','取消任务','cancel'):control('edit','复用参数','edit'))+control('log','任务详情','details')+
    (done?control('export','重新导出','export')+control('folder','打开目录','folder'):active(j)?'':(j.source||j.master?control('export','重新导出','export'):canRetry?control('reset','重新排队','retry'):'')+control('x','移除记录','remove'));
  return '<div class="job" data-id="'+j.id+'">'+thumb(j)+'<button class="copy" data-op="'+(done?'play':'details')+'"><span class="clip">'+esc(s.prompt)+'</span><small class="clip">'+(j.source?'导出':modes[s.mode])+'　'+esc(output.result(j))+'　'+durationText(s)+'</small></button><span class="status '+j.status+'">'+esc(stageLabel(j))+'</span><div class="row">'+controls+'</div></div>'
}
let jobKey='',galleryKey='',refreshVersion=0;
async function refresh(){
  const seq=++refreshVersion;
  const next=await invoke('snapshot');
  if(seq!==refreshVersion)return;
  state=next;
  if(state.warning&&state.warning!==warned)toast(state.warning);
  warned=state.warning;
  const work=state.jobs.filter(active).reverse();
  const ended=state.jobs.filter(j=>!active(j)).sort((a,b)=>b.ended-a.ended);
  const recent=work.concat(ended.slice(0,50));
  $('qty').textContent=work.length;
  $('generate').querySelector('span').textContent=work.length||state.paused?'加入队列':'生成视频';
  $('pause').innerHTML=state.paused?icon('play')+'继续队列':icon('pause')+'暂停队列';
  $('pause').disabled=!state.paused&&!work.length;
  $('pause').title='当前任务继续运行，暂停后续任务';
  $('clean').disabled=!ended.some(j=>j.status!=='done');
  const key=recent.map(j=>j.id+':'+j.status).join();
  if(jobKey!==key||!$('jobs').childElementCount){
    jobKey=key;
    $('jobs').innerHTML=recent.map(jobRow).join('')||empty('assets','暂无生成任务');
    all('.job .thumb').forEach(el=>thumbs.observe(el));
  }
  for(const j of work){
    const badge=document.querySelector('.job[data-id="'+j.id+'"] .status');
    if(badge)badge.textContent=stageLabel(j)
  }
  const g=ended.filter(j=>j.status==='done').map(j=>j.id).join();
  if(g!==galleryKey&&library)cards();
  galleryKey=g;
  await showStage()
}
function elapsed(ms){
  const s=Math.floor(Math.max(0,ms)/1000);
  return Math.floor(s/60)+':'+String(s%60).padStart(2,'0')
}
async function showStage(){
  const job=jobFor(selected)||state.jobs.find(running)||state.jobs.find(j=>j.status==='done');
  const live=job&&running(job),finished=job?.status==='done';
  viewing=job?.id||0;
  const p=job?.progress;
  const key=[viewing,job?.status,job?.preview,job?.preview?p.step:''].join();
  $('stageFoot').hidden=!!live;
  $('progress').hidden=!live;
  $('wave').hidden=finished||!!job?.preview;
  $('wave').dataset.busy=live?'yes':'no';
  $('viewTitle').textContent=live?'生成预览':'预览';
  if(live){
    const steps=hasSteps(p)&&job.encoded==null;
    const percent=job.encoded??(steps?p.step/p.total*100:null);
    $('dimensions').textContent=outputDimensions(job.spec,job.source_size).join(' × ');
    const label=stageLabel(job);
    if($('progress').dataset.label!==label){
      $('progress').dataset.label=label;
      $('progress').innerHTML='<div class="row"><span>'+esc(label)+'</span><span></span></div><div class="bar">'+(percent!==null?'<i style="width:'+percent+'%"></i>':'<i class="busy"></i>')+'</div>'
    }
    $('progress').querySelector('span:last-child').textContent=(steps&&p.seconds?p.seconds.toFixed(1)+' s / '+(p.stage==='滑窗'?'窗':'步')+'　':'')+elapsed(Date.now()-job.started);
  }
  if(!job)duration();
  if(key===viewKey)return;
  viewKey=key;
  const player=$('player'),draft=$('draft');
  player.pause();player.hidden=true;player.removeAttribute('src');player.load();
  draft.hidden=true;$('fallback').hidden=true;
  if(finished||job?.preview){
    try{
      const url=await assetURL(job,!finished);if(viewKey!==key)return;
      if(finished){
        $('dimensions').textContent=outputDimensions(job.spec,job.source_size).join(' × ');
        $('time').textContent=durationText(job.spec)+'   /   '+output.fps(job.spec)+' FPS';
        player.hidden=false;player.src=url;
      }
      else{draft.src=url+'?step='+p.step;draft.hidden=false}
    }catch(e){
      if(viewKey!==key)return;
      if(finished){$('fallback').hidden=false;toast(e)}else viewKey=''
    }
  }
}
$('player').onloadedmetadata=({target:v})=>{
  if(!v.hidden&&v.videoWidth)$('dimensions').textContent=v.videoWidth+' × '+v.videoHeight;
};
$('player').onerror=()=>{if(!$('player').hidden&&$('player').hasAttribute('src'))$('fallback').hidden=false};
$('draft').onerror=()=>{viewKey=''};
const reveal=(id=0,play=false)=>invoke('reveal',{id,play});
click('external',()=>reveal(viewing,true));
click('open',()=>reveal());click('libraryOpen',()=>reveal());
async function action(op,id=0){await invoke('action',{op,id});await refresh()}
click('pause',()=>action(state.paused?'resume':'pause'));
click('clean',()=>action('clear'));
for(const node of [$('cards'),$('jobs')])node.onclick=async e=>{
  const b=e.target.closest('[data-op]');if(!b)return;
  const j=jobFor(+b.closest('[data-id]').dataset.id);if(!j)return;
  const s=j.spec,id=j.id;
  switch(b.dataset.op){
    case 'edit':await edit(s);break;
    case 'export':output.open(j);break;
    case 'follow':selected=0;await showStage();break;
    case 'play':
      selected=id;tab(false);await showStage();$('player').play().catch(()=>{});break;
    case 'folder':await reveal(id);break;
    case 'details':
      $('detail').textContent=[s.prompt,modes[s.mode]+' · '+s.width+' × '+s.height+(s.extensions?.upscale||s.export?.resize||j.source_size?' → '+outputDimensions(s,j.source_size).join(' × '):'')+' · '+frameTotal(s)+' 帧 · '+(s.steps||'自动')+' 采样点 · 种子 '+s.seed,
        describeExtensions(s.extensions),
        new Date(id).toLocaleString()+' · '+stageLabel(j)+(j.started?' · '+elapsed((j.ended||Date.now())-j.started):''),
        output.description(s),j.actual_export?'实际导出 '+output.description({...s,export:j.actual_export}):'',...(j.fallback_reasons||[]),
        j.progress.peak,j.error||j.output,j.master?'无损母片 · '+j.master:''].filter(Boolean).join('\n');
      const log=document.querySelector('#info pre');log.textContent=await invoke('log_text',{id});
      log.hidden=!log.textContent;$('info').showModal();log.scrollTop=log.scrollHeight;break;
    case 'retry':await invoke('retry',{id});selected=0;await refresh();break;
    case 'remove':if(id===selected)selected=0;await action('remove',id);break;
    case 'cancel':await action('cancel',id);break;
  }
};
let prefs,bundled;
invoke('bundled_engine').then(path=>{bundled=path;if($('prefs').open)engineChoice()});
function engineChoice(){
  const b=$('useBundled');
  b.disabled=!bundled||prefs.engine===bundled;
  b.textContent=bundled&&prefs.engine===bundled?'已用内置':'使用内置';
  b.title=bundled||'当前安装包未附带引擎';
}
async function openSettings(tab){
  const mcp=await invoke('mcp_settings');
  prefs={...state.paths};
  hardware.prepare(tab);
  $('paths').innerHTML=Object.entries({engine:'生成引擎',model:'模型目录',output:'输出目录'}).map(([k,label])=>
    '<label>'+label+'</label><div class="row"><input readonly id="path-'+k+'" value="'+esc(prefs[k])+'">'+(k==='engine'?'<button class="small" id="useBundled"></button>':'')+btn('folder','选择'+label,'data-path="'+k+'"')+'</div>'
  ).join('')+'<div class="row" id="mcpRow"><label for="mcpOn">允许 MCP 控制</label><button class="small" id="copyMcp">复制配置</button><input type="checkbox" id="mcpOn"></div>';
  $('mcpOn').checked=mcp.enabled;
  $('copyMcp').onclick=async()=>{await navigator.clipboard.writeText(JSON.stringify(mcp.config,null,2));$('copyMcp').textContent='已复制'};
  engineChoice();$('prefs').showModal();health()
}
click('settings',()=>openSettings('paths'));
click('tuneMeters',()=>{
  $('monitorPanel').close();
  return openSettings('monitor')
});
$('paths').onclick=async e=>{
  if(e.target.id==='useBundled'&&bundled){
    prefs.engine=$('path-engine').value=bundled;engineChoice();clearHealth();return
  }
  const kind=e.target.closest('button')?.dataset.path;
  if(!kind)return;
  const [[p]=[]]=await invoke('pick',{kind,multiple:false});
  if(p){prefs[kind]=$('path-'+kind).value=p;engineChoice();clearHealth()}
};
click('save',async()=>{
  if(Object.keys(prefs).some(k=>prefs[k]!==state.paths[k]))await invoke('configure',{paths:prefs});
  await invoke('set_mcp',{enabled:$('mcpOn').checked});
  hardware.save();$('prefs').close();await Promise.all([refresh(),tuning.detect()])
});
all('[data-close]').forEach(el=>el.onclick=()=>el.closest('dialog').close());
click('min',()=>win.minimize());
const maxButton=$('max'),maxIcon=maxButton.querySelector('i');
let maxTimer;
async function syncMaxButton(){
  const maximized=await win.isMaximized();
  const glyph=maximized?'restore':'square';
  if(maxIcon.dataset.i===glyph)return;
  maxIcon.dataset.i=glyph;
  maxIcon.innerHTML=icon(glyph);
  maxButton.title=maximized?'还原':'最大化';
  maxButton.setAttribute('aria-label',maxButton.title);
}
// Native title-bar double clicks and system shortcuts can also change the state.
function scheduleMaxSync(){
  clearTimeout(maxTimer);
  maxTimer=setTimeout(syncMaxButton,60);
}
win.onResized(scheduleMaxSync);
syncMaxButton();
click('max',async()=>{await win.toggleMaximize();scheduleMaxSync()});
let quitting=false;
click('close',()=>win.close());
click('quit',()=>{quitting=true;win.close()});
win.onCloseRequested(e=>{
  if(!quitting&&state.jobs.some(running)){e.preventDefault();if(!$('confirm').open)$('confirm').showModal()}
});
let healthRevision=0;
function clearHealth(){
  healthRevision++;
  delete $('health').dataset.ready;
  $('health').textContent=''
}
async function health(){
  clearHealth();
  const revision=healthRevision;
  const ready=await invoke('ready')&&tuning.detected();
  if(revision!==healthRevision)return;
  $('health').dataset.ready=String(ready);
  $('health').textContent=ready?'引擎就绪':'请检查引擎与模型路径'
}
let preloadExports=true;
async function loop(){
  try{
    await refresh();
    if(preloadExports&&!state.jobs.some(running)&&(state.paused||!state.jobs.some(active))){
      preloadExports=false;
      setTimeout(()=>output.warmup(),0);
    }
  }catch(e){console.error(e)}
  setTimeout(loop,state.jobs.some(active)?700:3000)
}
setMode('t2va');loadParams(defaults);loop();tuning.detect();
