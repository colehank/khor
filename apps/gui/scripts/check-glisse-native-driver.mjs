// Pure protocol/DOM-contract tests. Does not claim a Windows installed run.
import assert from 'node:assert/strict';
import {readFile} from 'node:fs/promises';
import {validateNativeProcessFacts,validBundledUrl} from './installed-gui/glisse-windows-native.mjs';
import {glisseControlImplementation} from './installed-gui/glisse-comparison.mjs';
const facts={appAlive:true,imageMatches:true,descendsFromApp:true,profileMatches:true,windowFound:true,appPid:17,browserPid:23,browserName:'msedgewebview2.exe',appStart:'1234',browserStart:'1235',refreshHz:60};
assert.equal(validateNativeProcessFacts({...facts},17).browserPid,23);
for(const key of ['appAlive','imageMatches','descendsFromApp','profileMatches','windowFound'])assert.throws(()=>validateNativeProcessFacts({...facts,[key]:false},17));
for(const changed of [{appPid:18},{browserPid:0},{browserName:'chrome.exe'},{appStart:''},{browserStart:''}])assert.throws(()=>validateNativeProcessFacts({...facts,...changed},17));
for(const url of ['http://tauri.localhost/','https://tauri.localhost/index.html'])assert(validBundledUrl(url));
for(const url of ['https://example.com/','http://tauri.localhost.example/','http://127.0.0.1/','data:text/html,hello','bad'])assert(!validBundledUrl(url));
const control=({native=false,radio=false,segmented=false,tab=false}={})=>({
 hasAttribute:key=>native&&key==='data-navigation-glass-native',
 matches:selector=>selector==='[role=radiogroup]'&&(radio||segmented)||selector==='.lg-radio-group'&&radio,
 querySelector:selector=>selector==='.lg-radio'?radio:selector==='.lg-tab,.lg-tab-lens,.lg-segmented-thumb'&&(tab||segmented),
});
assert.equal(glisseControlImplementation(control({tab:true})),'glisse');
assert.equal(glisseControlImplementation(control({segmented:true})),'glisse','SDK SegmentedControl has role=radiogroup but is a spring control');
assert.equal(glisseControlImplementation(control({radio:true})),'glisse-radio-group');
assert.equal(glisseControlImplementation(control({native:true})),'native-navigation');
assert.equal(glisseControlImplementation(control()),'unknown');
const source=await readFile(new URL('./installed-gui/glisse-windows-native.mjs',import.meta.url),'utf8');
assert.deepEqual([...source.match(/StartsWith\('([^']+)'/)[1]].map(value=>value.charCodeAt(0)),[92,92,63,92],'PowerShell raw extended-path prefix');
assert(source.includes(String.raw`--user-data-dir(?:=|\s+)(?:"([^"]+)"|(\S+))`),'PowerShell regex escapes must not be JS doubled');
assert(source.includes('Get-NetTCPConnection')&&source.includes('Get-CimInstance')&&source.includes('Target.getTargetInfo'));
console.log('PASS installed Glisse native ownership refusal and exact SDK segmented-vs-radio DOM contract (not native acceptance)');
