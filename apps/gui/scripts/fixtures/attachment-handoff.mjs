// Actual attachment/viewport owners, with only the system keyboard animation
// controlled. No xterm, transport or native iOS acceptance is claimed here.
import assert from 'node:assert/strict';
import {mkdtempSync,writeFileSync,rmSync} from 'node:fs';
import {join,basename} from 'node:path';

export async function attachmentHandoff(page,{gui,base,evidence}) {
  const fixture=mkdtempSync(join(gui,'.attachment-handoff-check-'));
  writeFileSync(join(fixture,'index.html'),'<meta name="viewport" content="width=device-width,initial-scale=1"><style>body{margin:0}#root{height:var(--app-h,100dvh)}main{height:100%}</style><div id="root"></div><script type="module" src="./probe.tsx"></script>');
  writeFileSync(join(fixture,'probe.tsx'),`
import {useRef,useLayoutEffect} from 'react';import {createRoot} from 'react-dom/client';import {flushSync} from 'react-dom';
import {useAttachmentPanel} from '/src/hooks/use-attachment-panel';
import {followVisualViewport,footHeld,keyboardShown} from '/src/lib/viewport';followVisualViewport();
function Probe(){const field=useRef(null),viewport=useRef(null);const panel=useAttachmentPanel({field:()=>field.current,viewport,scope:'handoff',terminal:true});
useLayoutEffect(()=>{window.__panel={show:()=>flushSync(()=>panel.show()),close:(resume=true)=>flushSync(()=>panel.close(resume)),
state:()=>({open:panel.open,held:footHeld(),shown:keyboardShown(),height:viewport.current.getBoundingClientRect().height,mode:field.current.getAttribute('inputmode')})};});
return <main ref={viewport}><textarea ref={field} inputMode="text"/><button onClick={()=>panel.show()}>Open</button><button onClick={()=>panel.close()}>Close</button></main>;}
createRoot(document.getElementById('root')).render(<Probe/>);
`);
  try {
    await page.addInitScript(()=>{
      let cover=300,timer;
      const viewport=new EventTarget();Object.assign(viewport,{scale:1,offsetTop:0,offsetLeft:0});
      Object.defineProperties(viewport,{height:{get:()=>innerHeight-cover},width:{get:()=>innerWidth}});
      Object.defineProperty(window,'visualViewport',{configurable:true,value:viewport});
      const change=value=>{cover=value;viewport.dispatchEvent(new Event('resize'));};
      window.__finishKeyboardReturn=()=>change(300);
      document.addEventListener('focusin',event=>{
        if(!event.target?.matches('textarea'))return;
        clearTimeout(timer);
        if(event.target.getAttribute('inputmode')==='text'){
          change(window.__returnCover??160);
          if(window.__returnCover===undefined)timer=setTimeout(window.__finishKeyboardReturn,45);
        }else change(0);
      });
    });
    await page.goto(`${base}/${basename(fixture)}/index.html`);
    await page.locator('textarea').focus();await page.waitForTimeout(250);
    evidence.before=await page.evaluate(()=>window.__panel.state());
    assert.equal(evidence.before.shown,true,'The initial system keyboard has settled');
    await page.evaluate(()=>window.__panel.show());await page.waitForTimeout(20);
    evidence.open=await page.evaluate(()=>window.__panel.state());
    assert.equal(evidence.open.held,300);
    // The old settled "shown" flag is deliberately still true while the
    // keyboard is lowered. Returning it starts at 160px, then reaches 300px.
    evidence.firstFrame=await page.evaluate(()=>{window.__panel.close();return window.__panel.state();});
    assert.equal(evidence.firstFrame.height,evidence.before.height,'An explicit close retains the viewport through the first returning-keyboard frame');
    assert.equal(evidence.firstFrame.held,300);
    evidence.repeatedClose=await page.evaluate(()=>{window.__panel.close(false);return window.__panel.state();});
    assert.equal(evidence.repeatedClose.mode,'text','A late completion cannot lower the returning keyboard again');
    assert.equal(evidence.repeatedClose.height,evidence.before.height);
    await page.waitForTimeout(250);
    evidence.settled=await page.evaluate(()=>window.__panel.state());
    assert.equal(evidence.settled.height,evidence.before.height);
    assert.equal(evidence.settled.held,null,'The settled system keyboard releases the temporary reservation');
    // A short, stationary intermediate frame is still a returning keyboard.
    // Hold it beyond the normal settling interval, then complete the return.
    await page.evaluate(()=>{window.__returnCover=160;window.__panel.show();});
    await page.waitForFunction(()=>!window.__panel.state().shown);
    await page.evaluate(()=>window.__panel.close());
    await page.waitForTimeout(220);
    evidence.paused=await page.evaluate(()=>window.__panel.state());
    assert.equal(evidence.paused.height,evidence.before.height,'An intermediate keyboard height cannot resize the terminal');
    assert.equal(evidence.paused.held,300);
    await page.evaluate(()=>window.__finishKeyboardReturn());
    await page.waitForTimeout(250);
    evidence.resumed=await page.evaluate(()=>window.__panel.state());
    assert.equal(evidence.resumed.height,evidence.before.height);
    assert.equal(evidence.resumed.held,null);
    // A busy iOS webview can deliver its first resize after the old
    // 1.5 s fallback. Wait with the original field focused and no cover.
    await page.evaluate(()=>{window.__returnCover=0;window.__panel.show();});
    await page.waitForFunction(()=>!window.__panel.state().shown);
    await page.evaluate(()=>window.__panel.close());
    await page.waitForTimeout(1800);
    evidence.delayed=await page.evaluate(()=>window.__panel.state());
    assert.equal(evidence.delayed.height,evidence.before.height,'Keep the band until the first delayed viewport resize');
    assert.equal(evidence.delayed.held,300);
    await page.evaluate(()=>{window.__returnCover=160;window.__finishKeyboardReturn();});
    await page.waitForFunction(()=>window.__panel.state().held===null,null,{timeout:1000});
    evidence.returned=await page.evaluate(()=>window.__panel.state());
    assert.equal(evidence.returned.height,evidence.before.height);
    // If the keyboard really is shorter, the reservation must still expire.
    await page.evaluate(()=>window.__panel.show());
    await page.waitForFunction(()=>!window.__panel.state().shown);
    await page.evaluate(()=>window.__panel.close());
    await page.waitForFunction(()=>window.__panel.state().held===null,null,{timeout:2500});
    evidence.shorter=await page.evaluate(()=>window.__panel.state());
    assert.equal(evidence.shorter.height,evidence.before.height+140);
    // A focused field with a hardware keyboard may never get a resize.
    await page.evaluate(()=>{window.__returnCover=0;window.__panel.show();});
    await page.waitForFunction(()=>!window.__panel.state().shown);
    await page.evaluate(()=>window.__panel.close());
    await page.waitForFunction(()=>window.__panel.state().held===null,null,{timeout:4000});
    evidence.uncovered=await page.evaluate(()=>window.__panel.state());
    assert.equal(evidence.uncovered.height,evidence.before.height+300);
  }finally {rmSync(fixture,{recursive:true,force:true});}
}
