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
source.with_name('check-history-scroll-diagnostic.mjs').write_text(text)
