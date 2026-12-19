'use strict';

function outputDimensions(s){
  const {width,height}=s,up=s.extensions?.upscale;
  if(!up)return [width,height];
  if(up.size)return up.size;
  // The engine multiplies as float, then rounds to the nearest 32 pixels.
  return [width,height].map(v=>Math.max(32,Math.round(Math.fround(v*Math.fround(up.scale))/32)*32));
}

function describeExtensions(ext={}){
  const {draft,sparse,window:w,strict,serve,upscale:u}=ext;
  return [draft&&('草稿 '+draft.scale+'× · '+(draft.steps?draft.steps+' 步':'自动')),
    sparse?'稀疏 '+sparse+' 潜帧':'',w&&('滑窗 '+w.frames+' / 重叠 '+w.overlap+' · '+w.blend),
    strict&&'严格显存',serve&&'常驻引擎',u&&('3D 超分 '+(u.size?u.size.join(' × '):u.scale+'×'))].filter(Boolean).join('　');
}

function createExtensions(){
  const panels=all('#advancedTabs button');
  const blocks=all('#advanced [data-feature]');
  let caps={}, revision=0;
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
    $('previewOption').hidden=!caps.preview;
    for(const block of blocks){
      const feature=block.dataset.feature,enabled=block.querySelector('[type=checkbox]').checked;
      // A reused job may need a feature the newly selected engine lacks.
      // Keep its switch accessible so the user can explicitly turn it off.
      block.hidden=!caps[feature]&&!enabled;
      for(const el of block.querySelectorAll('input:not([type=checkbox]),select,button'))el.disabled=!enabled;
    }
    $('processOptions').hidden=!$('processOptions').querySelector('[data-feature]:not([hidden])');
    for(const button of panels.slice(1)){
      button.hidden=!$(button.dataset.panel).querySelector('[data-feature]:not([hidden])');
    }
    $('advancedTabs').hidden=panels.slice(1).every(b=>b.hidden);
    if(panels.some(b=>b.hidden&&b.classList.contains('selected')))select('compute');
    const sizing=$('upMode').value==='size';
    $('upMode').options[0].hidden=!caps.scale&&sizing;
    $('upMode').options[1].hidden=!caps.size&&!sizing;
    $('sizeFields').hidden=!sizing;
    $('scaleField').hidden=sizing;
    for(const id of ['upWidth','upHeight','upScale'])$(id).disabled=!$('upscaleOn').checked||(id==='upScale'?sizing:!sizing);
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
    $('windowOn').checked=!!w;
    $('windowFrames').value=w?.frames??39;
    $('overlap').value=w?.overlap??22;
    $('blend').value=w?.blend??'pin';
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
    const result=await invoke('engine_features');
    if(seq!==revision)return;
    caps={...result,upscale:result.scale||result.size};
    if(!$('upscaleOn').checked)$('upMode').value=caps.size&&!caps.scale?'size':'scale';
    sync()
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
    if(ext.draft&&num('steps')&&(num('steps')<3||ext.draft.steps>num('steps')-2))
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
    for(const block of blocks){
      const feature=block.dataset.feature;
      if(feature!=='serve'&&block.querySelector('[type=checkbox]').checked&&!caps[feature])
        return invalid(block.closest('section').id,'当前引擎不支持该选项，请关闭或切换引擎');
    }
    if(u&&!caps[u.size?'size':'scale'])return invalid('upscale','当前引擎不支持该输出方式');
    return true;
  }
  click('pickUp',async()=>{
    const [[path]=[]]=await invoke('pick',{kind:'upscaler',multiple:false});
    if(path){$('upDir').value=path;clearEstimate()}
  });
  $('advanced').addEventListener('input',sync);
  return {load,read,current,select,detect,validate,open(){select('compute');sync()}};
}
