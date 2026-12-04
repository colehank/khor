import assert from 'node:assert/strict';
import path from 'node:path';
import {checkGlassReadability} from './glass-readability-checks.mjs';

async function edgePixels(page) {
  await page.evaluate(() => {
    const glass=document.querySelector('[data-chat-box]'),root=document.querySelector('[data-khor-glass-backdrop]'),scroll=document.querySelector('[data-chat-scroll]');
    const row=[...root.children].reverse().find(el=>el.getBoundingClientRect().height>=glass.offsetHeight);
    if(!row)throw new Error('The real transcript needs a row spanning the writing surface');
    row.dataset.liquidGlassTestBackground=row.style.background;
    row.style.background='repeating-linear-gradient(90deg,var(--foreground) 0 var(--gap-xxs),var(--background) var(--gap-xxs) var(--gap-in))';
    scroll.dispatchEvent(new WheelEvent('wheel',{deltaY:-180,bubbles:true}));
    scroll.scrollTop+=row.getBoundingClientRect().top-glass.getBoundingClientRect().top;
    scroll.dispatchEvent(new Event('scroll'));
  });
  await page.waitForTimeout(900);
  const target=page.locator('[data-chat-box]'),canvas=target.locator('[data-khor-glass-layer] > canvas');
  await page.waitForFunction(()=>document.querySelector('[data-chat-box]')?.dataset.khorGlass==='webgl');
  const rect=await target.boundingBox(),clip={x:Math.ceil(rect.x),y:Math.ceil(rect.y),width:Math.floor(rect.width),height:Math.floor(rect.height)};
  const shown=await page.screenshot({clip});
  await canvas.evaluate(el=>el.style.visibility='hidden');
  const hidden=await page.screenshot({clip});
  await canvas.evaluate(el=>el.style.removeProperty('visibility'));
  const response=await page.evaluate(async images=>{
    const pixels=async data=>{const image=new Image();image.src='data:image/png;base64,'+data;await image.decode();const c=document.createElement('canvas');c.width=image.width;c.height=image.height;const ctx=c.getContext('2d');ctx.drawImage(image,0,0);return ctx.getImageData(0,0,c.width,c.height);};
    const [a,b]=await Promise.all(images.map(pixels));let edge=0,centre=0,en=0,cn=0;
    for(let y=0;y<a.height;y++)for(let x=0;x<a.width;x++){
      const perimeter=y<8&&x>a.width*.25&&x<a.width*.75;
      const inside=x>a.width*.4&&x<a.width*.6&&y>a.height*.4&&y<a.height*.6;
      if(!perimeter&&!inside)continue;
      const i=(y*a.width+x)*4,delta=Math.max(...[0,1,2].map(k=>Math.abs(a.data[i+k]-b.data[i+k])));
      if(perimeter){edge+=delta;en++;}if(inside){centre+=delta;cn++;}
    }
    return {edge:edge/en,centre:centre/cn};
  },[shown.toString('base64'),hidden.toString('base64')]);
  await page.evaluate(()=>{for(const row of document.querySelectorAll('[data-liquid-glass-test-background]')){row.style.background=row.dataset.liquidGlassTestBackground;delete row.dataset.liquidGlassTestBackground;}});
  assert(response.edge>1,'Actual GPU pixels must affect the visible rim, beyond a CSS border');
  assert(response.centre<1,'The GPU perimeter layer must leave the centre stable');
  return response;
}

function readingPoint(scroll, saved) {
  const rect=scroll.getBoundingClientRect();
  const paragraph=[...scroll.querySelectorAll('p')].find(el=>saved
    ? el.textContent===saved.text
    : el.getBoundingClientRect().top>rect.top+100&&el.getBoundingClientRect().bottom<rect.bottom-100);
  if(!paragraph)throw new Error('The reading paragraph disappeared');
  return {text:paragraph.textContent,top:paragraph.getBoundingClientRect().top-rect.top};
}

/** The production App and real material adapter. Fixture transport only;
 * browser engines do not stand in for physical iPhone/Android performance. */
export async function checkLiquidGlass(browser, {port, report, engine, widths=[1280,390], themes=['light','dark']}) {
  const errors = [], measurements = [];
  for (const width of widths) for (const theme of themes) {
    const name = `liquid-glass-${engine}-${width}-${theme}`;
    const context = await browser.newContext({viewport: {width,height:844}, colorScheme:theme, isMobile:width<500, hasTouch:width<500});
    await context.addInitScript(() => {
      const original = window.matchMedia.bind(window), media = original('(prefers-reduced-transparency: reduce)');
      let reduced = false;
      Object.defineProperty(media,'matches',{get:()=>reduced});
      window.matchMedia = query => query==='(prefers-reduced-transparency: reduce)' ? media : original(query);
      window.__reduceGlass = value => { reduced=value; media.dispatchEvent(new Event('change')); };
    });
    const page = await context.newPage();
    page.setDefaultTimeout(20000);
    page.on('pageerror', error => errors.push(`${name}: ${error}`));
    try {
      await page.goto(`http://127.0.0.1:${port}/app/?scene=codex&sample=previous&theme=${theme}`);
      await page.locator(`html[data-theme="${theme}"]`).waitFor();
      const field = page.locator('[data-chat-input]:visible');
      await field.waitFor();
      await page.waitForFunction(() => document.querySelector('[data-chat-box][data-khor-glass="webgl"]'));
      const root = page.locator('[data-khor-glass-backdrop]'), scroll = page.locator('[data-chat-scroll]:visible');
      const initial = await page.locator('[data-chat-box]').boundingBox();
      await field.fill('中文草稿\n'+'自动增高的输入内容。'.repeat(30));
      assert.equal(await field.evaluate(el=>document.activeElement===el),true,'Material creation preserves input/focus ownership');
      const grown = await page.locator('[data-chat-box]').boundingBox();
      assert(grown.height>initial.height,'The existing composer still grows around the draft');
      await field.fill('保留这份草稿');
      await page.waitForFunction(()=>[...document.querySelectorAll('[data-chat-column] img')].every(image=>image.complete));
      await scroll.evaluate(el=>{el.dispatchEvent(new WheelEvent('wheel',{deltaY:-180,bubbles:true}));el.scrollTop=Math.max(0,el.scrollHeight-el.clientHeight-180);});
      await page.waitForTimeout(250);
      const before = await scroll.evaluate(el=>({top:el.scrollTop,height:el.clientHeight}));
      const anchor = await scroll.evaluate(readingPoint);
      await root.evaluate(el=>{const row=el.querySelector('[data-index]');if(row)row.style.backgroundColor='var(--fill)';});
      await page.waitForTimeout(450);
      await page.waitForFunction(() => document.querySelector('[data-chat-box][data-khor-glass="webgl"]'));
      assert.equal(await field.inputValue(),'保留这份草稿');
      const rendering = await page.locator('[data-chat-box]').evaluate(el=>{
        const holder=el.querySelector('[data-khor-glass-layer]'), canvas=holder.querySelector('canvas');
        const css=getComputedStyle(el),sample=document.createElement('canvas');sample.width=sample.height=1;
        const ink=sample.getContext('2d');ink.fillStyle=css.backgroundColor;ink.fillRect(0,0,1,1);
        const blurredAncestors=[];
        for(let parent=el.parentElement;parent;parent=parent.parentElement){
          const style=getComputedStyle(parent);
          if([style.filter,style.backdropFilter||style.webkitBackdropFilter].some(value=>[...value.matchAll(/blur\(([\d.]+)/g)].some(match=>Number(match[1])>0)))blurredAncestors.push(parent.tagName);
        }
        return {state:el.dataset.khorGlass,mask:getComputedStyle(holder).maskImage,
          blurredAncestors,
          fillAlpha:ink.getImageData(0,0,1,1).data[3]/255,blur:Number((css.backdropFilter||css.webkitBackdropFilter).match(/blur\(([\d.]+)/)?.[1]??0),
          size:canvas?[canvas.width,canvas.height]:[],layers:el.querySelectorAll('[data-khor-glass-layer]').length,
          captures:document.querySelector('[data-khor-glass-backdrop]')?.dataset.liquidGlassCaptures};
      });
      assert.equal(rendering.state,'webgl');
      assert(rendering.fillAlpha>0&&rendering.fillAlpha<1,'The control material retains a translucent tint');
      assert.deepEqual(rendering.blurredAncestors,[],'An ancestor must not blur the entire writing surface');
      assert.equal(rendering.layers,1,'One material layer, not one layer per streamed chunk');
      assert(rendering.size.every(value=>value>0),'The library presents actual GPU output');
      assert(rendering.mask.includes('data:image/svg+xml'),'Refraction stays at the rounded perimeter');
      const after = await scroll.evaluate(el=>({top:el.scrollTop,height:el.clientHeight}));
      assert.equal(after.height,before.height,'Glass never resizes the reading viewport');
      const kept = await scroll.evaluate(readingPoint,anchor);
      assert(Math.abs(kept.top-anchor.top)<2,'Material refresh preserves the reading paragraph while the virtualizer measures rows: '+JSON.stringify({anchor,kept,before,after}));
      await page.screenshot({path:path.join(report,name+'.png')});
      const readability=width===390?await checkGlassReadability(page,{report,name}):undefined;
      const pixelResponse=await edgePixels(page);
      await page.emulateMedia({reducedMotion:'reduce'});
      const transitions=await page.locator('[data-session-header] > :is([data-glass-circle],[data-deck-pill]),[data-chat-box]').evaluateAll(elements=>elements.map(el=>getComputedStyle(el).transitionDuration));
      assert(transitions.every(value=>value.split(',').every(duration=>parseFloat(duration)===0)),'Reduced motion removes material transitions');
      await page.emulateMedia({reducedMotion:'no-preference'});
      await page.evaluate(()=>window.__reduceGlass(true));
      await page.waitForFunction(()=>!document.querySelector('[data-khor-glass-layer], [data-liquid-glass-backdrop]'));
      assert.equal(await field.inputValue(),'保留这份草稿','Reduced transparency preserves the draft');
      // Exercise the actual CSS media rule as well as the capture lifecycle.
      // WebKit has no equivalent per-context reduced-transparency emulation.
      if(engine==='chromium'){
        const session=await context.newCDPSession(page);
        await session.send('Emulation.setEmulatedMedia',{features:[{name:'prefers-reduced-transparency',value:'reduce'}]});
        for(const focused of [false,true]){
          await field.evaluate((el,focused)=>focused?el.focus({preventScroll:true}):el.blur(),focused);
          await page.waitForTimeout(300);
          const opaque=await page.locator('[data-session-header] > :is([data-glass-circle],[data-deck-pill]),[data-chat-box]').evaluateAll(elements=>elements.every(el=>{
            const style=getComputedStyle(el),canvas=document.createElement('canvas');canvas.width=canvas.height=1;const ctx=canvas.getContext('2d');ctx.fillStyle=style.backgroundColor;ctx.fillRect(0,0,1,1);
            return ctx.getImageData(0,0,1,1).data[3]===255&&(style.backdropFilter||style.webkitBackdropFilter)==='none';
          }));
          assert(opaque,'Reduced transparency keeps every control opaque, including focused input');
        }
        await session.send('Emulation.setEmulatedMedia',{features:[]});await session.detach();
      }
      await page.evaluate(()=>window.__reduceGlass(false));
      await page.waitForFunction(()=>document.querySelector('[data-chat-box][data-khor-glass="webgl"]'));
      assert.equal(await field.inputValue(),'保留这份草稿');
      if(width===390&&theme==='dark'){
        await page.goto(`http://127.0.0.1:${port}/app/?scene=stream&theme=${theme}`);
        const streamingField=page.locator('[data-chat-input]:visible');await streamingField.waitFor();
        await page.locator('[data-chat-stop]').waitFor();
        await streamingField.fill('流式输出期间继续写草稿');
        const earlier=await root.innerText();
        await page.waitForFunction(previous=>document.querySelector('[data-khor-glass-backdrop]')?.innerText!==previous,earlier);
        assert.equal(await streamingField.inputValue(),'流式输出期间继续写草稿');
        assert.equal(await page.locator('[data-chat-box] > [data-khor-glass-layer]').count(),1);
        await page.locator('[data-chat-stop]').click();
      }
      measurements.push({width,theme,rendering,before,after,anchorDelta:kept.top-anchor.top,pixelResponse,readability});
    } catch(error) {
      errors.push(`${name}: ${error.stack??error}`);
      await page.screenshot({path:path.join(report,name+'-failure.png')}).catch(()=>{});
    } finally { await context.close(); }
  }
  const context=await browser.newContext({viewport:{width:390,height:844}}),page=await context.newPage();
  try{
    await page.addInitScript(()=>{
      const original=HTMLCanvasElement.prototype.getContext;
      HTMLCanvasElement.prototype.getContext=function(type,...args){return /webgl/i.test(type)?null:original.call(this,type,...args);};
      if(typeof OffscreenCanvas!=='undefined'){
        const offscreen=OffscreenCanvas.prototype.getContext;
        OffscreenCanvas.prototype.getContext=function(type,...args){return /webgl/i.test(type)?null:offscreen.call(this,type,...args);};
      }
    });
    await page.goto(`http://127.0.0.1:${port}/app/?scene=stream`);
    const field=page.locator('[data-chat-input]:visible');await field.fill('GPU 不可用仍可输入');
    await page.waitForTimeout(400);
    assert.equal(await page.locator('[data-khor-glass-layer], [data-liquid-glass-backdrop]').count(),0,'Unsupported GPU releases capture resources');
    assert.equal(await field.inputValue(),'GPU 不可用仍可输入');
  }catch(error){errors.push(`GPU fallback ${engine}: ${error.stack??error}`);}
  finally{await context.close();}
  return {name:`Conversation liquid glass ${engine}`,measurements,errors};
}
