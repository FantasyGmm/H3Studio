'use strict';

function scaledDimensions(input,percent){
  return input.map(v=>Math.round(v*percent/200)*2);
}
function outputDimensions(s,input){
  const size=input||generatedDimensions(s);
  return s.export?.resize?scaledDimensions(size,s.export.resize.percent):size;
}
function generatedDimensions(s){
  const {width,height}=s,up=s.extensions?.upscale;
  if(!up)return [width,height];
  if(up.size)return up.size;
  // The engine multiplies as float, then rounds to the nearest 32 pixels.
  return [width,height].map(v=>Math.max(32,Math.round(Math.fround(v*Math.fround(up.scale))/32)*32));
}

function supportedWindow(w){
  return !!w&&Array.from($('blend').options).some(option=>option.value===w.blend);
}
function describeExtensions(ext={}){
  const {draft,sparse,window:w,strict,serve,upscale:u}=ext;
  return [draft&&('草稿 '+draft.scale+'× · '+(draft.steps?draft.steps+' 步':'自动')),
    sparse?'稀疏 '+sparse+' 潜帧':'',supportedWindow(w)&&('滑窗 '+w.frames+' / 重叠 '+w.overlap+' · '+w.blend),
    strict&&'严格显存',serve&&'常驻引擎',u&&('3D 超分 '+(u.size?u.size.join(' × '):u.scale+'×'))].filter(Boolean).join('　');
}

function createExtensions(){
  const panels=all('#advancedTabs button');
  const blocks=all('#advanced [data-feature]');
  let caps={}, revision=0, probing=false;
  const supports=flag=>!!caps.flags?.includes(flag);
  function available(el,ok){
    el.disabled=!ok;
    if(!ok){
      if(!el.hasAttribute('data-original-title'))el.dataset.originalTitle=el.title;
      el.title='当前引擎不支持';
    }else if(el.hasAttribute('data-original-title')){
      el.title=el.dataset.originalTitle;
      delete el.dataset.originalTitle;
    }
  }
  function inputs(){
    const flags={last:'--last-image',audio:'--reference-audio',video:'--reference-video',image:'-i',middle:'-i'};
    for(const el of all('#assets [data-kind]'))available(el,supports(flags[el.dataset.kind]));
    for(const el of all('#loras input'))available(el,supports('--lora')&&supports('--lora-scale'));
  }
  function select(panel){
    for(const button of panels){
      const chosen=button.dataset.panel===panel;
      button.classList.toggle('selected',chosen);
      button.setAttribute('aria-pressed',String(chosen));
      $(button.dataset.panel).hidden=!chosen;
    }
  }
  for(const b of panels)b.onclick=()=>select(b.dataset.panel);
  function read(){
    return {
      draft:$('draftOn').checked?{scale:num('draftScale'),steps:num('draftSteps')}:null,
      sparse:$('sparseOn').checked?num('sparse'):0,
      window:$('windowOn').checked?{frames:num('windowFrames'),overlap:num('overlap'),blend:$('blend').value}:null,
      strict:$('strict').checked, serve:$('serve').checked,
      upscale:$('upscaleOn').checked?{dir:$('upDir').value.trim(),...($('upMode').value==='size'
        ?{size:[num('upWidth'),num('upHeight')]}:{scale:num('upScale')})}:null,
    };
  }
  function current(){
    return {width:num('width'),height:num('height'),extensions:read()};
  }
  function sync(){
    $('advancedTabs').hidden=false;
    if(!$('generate').dataset.busy)available($('generate'),!probing&&caps.detected);
    available($('steps'),supports('-l'));
    for(const [id,flag] of Object.entries({live:'--preview-dir',estimate:'--estimate-memory',
      gpu:'-g',ram:'--ram-budget',vram:'--vram-budget',kv:'--kv-cache-mib',rough:'--rough-mode',
      image_edge:'--reference-short-edge',video_edge:'--reference-video-short-edge',lora:'--lora'})){
      const el=$(id);
      if(id==='estimate'&&el.dataset.busy)continue;
      available(el,supports(flag));
      el.closest('label,.live,.loraHeading')?.classList.toggle('unsupported',el.disabled);
    }
    inputs();
    available(document.querySelector('[data-mode=fl2va]'),caps.keyframes);
    available(document.querySelector('[data-mode=ref2va]'),caps.references);
    for(const block of blocks){
      const feature=block.dataset.feature,toggle=block.querySelector('[type=checkbox]');
      available(toggle,caps[feature]);
      block.classList.toggle('unsupported',toggle.disabled);
      if(toggle.disabled&&caps.flags)toggle.checked=false;
      const enabled=toggle.checked&&!toggle.disabled;
      for(const el of block.querySelectorAll('input:not([type=checkbox]),select,button'))el.disabled=!enabled;
    }
    $('overlap').max=num('windowFrames')-1;
    $('upMode').options[0].disabled=!caps.scale;
    $('upMode').options[1].disabled=!caps.size;
    if(caps.upscale&&!caps[$('upMode').value]){
      $('upscaleOn').checked=false;
      $('upMode').value=caps.size?'size':'scale';
      return sync();
    }
    const sizing=$('upMode').value==='size';
    $('sizeFields').hidden=!sizing;
    $('scaleField').hidden=sizing;
    for(const id of ['upWidth','upHeight','upScale'])$(id).disabled=!caps.upscale||!$('upscaleOn').checked||(id==='upScale'?sizing:!sizing);
    const spec=current();
    $('upDimensions').textContent=outputDimensions(spec).join(' × ');
  }
  function load(ext={}){
    const {draft,sparse,window:w,strict,serve,upscale:u}=ext;
    $('strict').checked=!!strict;
    $('serve').checked=!!serve;
    $('draftOn').checked=!!draft;
    $('draftScale').value=draft?.scale??0.5;
    $('draftSteps').value=draft?.steps||'';
    $('sparseOn').checked=!!sparse;
    $('sparse').value=sparse||2;
    const valid=supportedWindow(w);
    $('windowOn').checked=valid;
    $('windowFrames').value=valid?w.frames:39;
    $('overlap').value=valid?w.overlap:22;
    $('blend').value=valid?w.blend:'pin';
    $('upscaleOn').checked=!!u;
    $('upDir').value=u?.dir??'';
    $('upMode').value=u?.size||(!u&&caps.size&&!caps.scale)?'size':'scale';
    $('upScale').value=u?.scale??2;
    $('upWidth').value=u?.size?.[0]??num('width')*2;
    $('upHeight').value=u?.size?.[1]??num('height')*2;
    sync();
  }
  async function detect(){
    const seq=++revision;
    probing=true;
    available($('generate'),false);
    const result=await invoke('engine_features');
    if(seq!==revision)return;
    probing=false;
    caps={...result,upscale:result.scale||result.size};
    if(!$('upscaleOn').checked)$('upMode').value=caps.size&&!caps.scale?'size':'scale';
    sync();updateAdvanced();duration();
    if($('prefs').open)health();
  }
  function validate(){
    for(const el of all('#advanced input:enabled')){
      if(el.closest('[hidden]:not(section)')||el.checkValidity())continue;
      select(el.closest('section').id);
      el.reportValidity();
      return false;
    }
    const ext=read(),w=ext.window,u=ext.upscale;
    function invalid(page,text){select(page);toast(text);return false}
    if(ext.draft&&supports('-l')&&num('steps')&&(num('steps')<3||ext.draft.steps>num('steps')-2))
      return invalid('sampling','草稿至少需要 3 个采样点，并保留一步细化');
    if(w){
      if(w.frames>=num('frames')||w.overlap>=w.frames)return invalid('sampling','重叠帧数须小于窗口，窗口须小于单段帧数');
      const first=mode==='fl2va'&&sources[mode].length===1&&sources[mode][0].kind==='image';
      if(mode!=='t2va'&&!(first&&w.blend!=='average'))return invalid('sampling','滑窗支持文生视频或仅首帧，平均融合仅支持文生视频');
    }
    if(u){
      const [w,h]=outputDimensions(current());
      if(w>4096||h>4096||w<num('width')||h<num('height')||(w===num('width')&&h===num('height')))
        return invalid('upscale','超分尺寸须放大画布，宽高不超过 4096');
    }
    if(u&&!caps[u.size?'size':'scale'])return invalid('upscale','当前引擎不支持该输出方式');
    return true;
  }
  click('pickUp',async()=>{
    const [[path]=[]]=await invoke('pick',{kind:'upscaler',multiple:false});
    if(path){$('upDir').value=path;clearEstimate()}
  });
  $('advanced').addEventListener('input',sync);
  return {load,read,current,select,detect,validate,inputs,supports,detected:()=>!probing&&caps.detected,open(){select('compute');sync()}};
}
