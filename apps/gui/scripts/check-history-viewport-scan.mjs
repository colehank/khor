// Actual coordinate function, bounded traversal counters; not a frame benchmark.
import assert from 'node:assert/strict';
import {readFileSync} from 'node:fs';
import {stripTypeScriptTypes} from 'node:module';
const source=stripTypeScriptTypes(readFileSync('src/lib/history-viewport.ts','utf8'),{mode:'strip'}).replace(/^import .*;\n/gm,'').replaceAll('export ','');
class GeometryElement {constructor(properties){Object.assign(this,properties)}}
const historyViewport=Function('measureRead','HTMLElement',source+';return historyViewport;')(()=>()=>{},GeometryElement);
let geometry=0,descendantScans=0;
const row=(entry,start,end,top,height,extra={})=>new GeometryElement({dataset:{historyEntry:entry,historyStart:String(start),historyEnd:String(end)},getBoundingClientRect(){geometry++;return{top,bottom:top+height,height}},hasAttribute:name=>name==='data-history-row',querySelectorAll(){descendantScans++;return[]},...extra});
const children=[{hasAttribute:()=>false},row('before',0,20,-200,100),row('first',20,200,0,200),row('next',200,600,200,400),row('after',600,800,900,200)];
const pane={scrollTop:100,scrollHeight:1400,clientHeight:600,closest:()=>null,getBoundingClientRect:()=>({top:50,bottom:650}),querySelector:selector=>{assert.equal(selector,'[data-history-body] > [data-virtual-list]');return{children}},querySelectorAll(){throw Error('primary history must not recursively discover nested virtual lists on each scroll')}};
assert.deepEqual(historyViewport(pane,false),{entry:'first',from:65,to:600,tail:false});
assert.equal(geometry,4,'only the bounded primary mounted rows are measured');assert.equal(descendantScans,2,'offscreen bodies do not scan text source markers');
const append=row('appended',600,900,600,300);children.push(append);assert.equal(historyViewport(pane,false).to,650,'new rows are read immediately without an observer cache');children.splice(children.indexOf(append),1);
const fallback={...pane,querySelector:()=>null,querySelectorAll:()=>children.filter(node=>node.dataset)};assert.deepEqual(historyViewport(fallback,false),{entry:'first',from:65,to:600,tail:false},'non-chat and older markup keeps the established fallback');
console.log('PASS viewport coordinates with bounded primary row traversal, immediate structure updates and fallback parity (not native performance)');
