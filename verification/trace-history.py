"""Instrument the exact failed source in memory; never merge this diagnostic."""
from pathlib import Path

source = Path('apps/gui/scripts/check-history-scroll-ui.mjs')
text = source.read_text()
anchor = "cacheDir:join(evidence,'vite-cache'),"
assert text.count(anchor) == 1
plugin = """plugins:[{name:'history-prefetch-trace',enforce:'pre',transform(code,id){
if(!id.endsWith('/use-history-prefetch.ts'))return;
return code.replace('const top=Math.max(0,position.top);',`const top=Math.max(0,position.top);((globalThis as any).__prefetchTrace??=[]).push({at:performance.now(),position:{...position},inputActive,touchY,pointer,lastInputAt,direction:direction.current,pageLayout:pageLayout&&{...pageLayout,owner:undefined},older:state.window.older,newer:state.window.newer,busy:state.busy,hasRoom:historyWindowHasRoom(state.window)});`)
.replace('if(accepted){armed.current=false;',`((globalThis as any).__prefetchTrace??=[]).push({decision:true,accepted,at:performance.now(),target,position:{...position},inputActive,lastInputAt,direction:direction.current,armed:armed.current,uncoveredTop,filling});if(accepted){armed.current=false;`);
}}],"""
text = text.replace(anchor, anchor + plugin)
text = text.replace('calls:window.__scrollWire?.calls,leases:',
                    'trace:window.__prefetchTrace,calls:window.__scrollWire?.calls,leases:')
text = text.replace('calls},null,2));',
                    'calls,trace:await page.evaluate(()=>window.__prefetchTrace)},null,2));')

continuation = """if(String(error).includes('Approaching the top')){const trail=[];const pane=page.locator('[data-chat-scroll]');const bounds=await pane.boundingBox();await page.mouse.move(bounds.x+bounds.width/2,bounds.y+bounds.height/2);for(let extra=0;extra<96;extra++){const state=await page.evaluate(()=>{const p=document.querySelector('[data-chat-scroll]');return {top:p.scrollTop,height:p.scrollHeight,viewport:p.clientHeight,held:!!window.__scrollWire.held,busy:document.querySelector('[data-chat-column]')?.getAttribute('aria-busy')};});trail.push(state);if(state.held&&state.busy==='true')break;await page.mouse.wheel(0,-bounds.height*.8);await page.waitForTimeout(60);}writeFileSync(join(evidence,name+'-continuation.json'),JSON.stringify(trail,null,2));}throw error;}"""
text=text.replace('throw error;}\n   finally{await context.close();}',continuation+'\n   finally{await context.close();}')
source.with_name('check-history-scroll-diagnostic.mjs').write_text(text)
