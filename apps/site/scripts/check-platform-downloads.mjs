// Check the rendered controls, not just the release data behind the page.
import assert from 'node:assert/strict';
import {readFileSync} from 'node:fs';

const option=(name,fallback)=>{
  const at=process.argv.indexOf(name);
  return at===-1?fallback:process.argv[at+1];
};
const html=readFileSync(option('--html','dist/index.html'),'utf8');
const {downloads}=JSON.parse(readFileSync(option('--downloads','dist/download.json'),'utf8'));
const available=downloads.some(item=>item.platform==='Android App');
const controls=[...html.matchAll(/<(a|button)\b([^>]*)>([\s\S]*?)<\/\1>/g)]
  .filter(([, ,attrs,body])=>/\bclass=["'][^"']*\bplatform-option\b/.test(attrs)&&/<span>\s*Android\s*<\/span>/.test(body));
assert(controls.length>0,'The rendered page must include its Android platform control');
for(const [,tag,attrs]of controls){
  if(available){
    assert.equal(tag,'a','A published Android APK must render a download link, not a Coming soon button');
    assert(/\bhref=["'][^"']*\/download\/\?platform=android["']/.test(attrs),'Android must link to its download options');
    assert(!/\bdata-unavailable\b/.test(attrs),'A published APK cannot be marked unavailable');
  }else{
    assert.equal(tag,'button','An unavailable platform must not offer a missing download');
    assert(/\bdata-unavailable\b/.test(attrs));
  }
}
console.log(`Rendered Android controls: ${controls.length}; APK available: ${available}; PASS`);
