// Source-only integration checks for native Glisse facades and rich choices.
import assert from "node:assert/strict";
import {mkdirSync,writeFileSync} from "node:fs";
import path from "node:path";
import {fileURLToPath} from "node:url";
import {build} from "esbuild";
import {chromium} from "playwright-core";
const gui=fileURLToPath(new URL("..",import.meta.url));
const artifacts=process.env.KHOR_GLISSE_CONTROLS_OUT ?? "/Volumes/disk0/Khor/caches/tmp/glisse-controls-20261204";
mkdirSync(artifacts,{recursive:true});
const fixture=`
import React,{useRef,useState} from "react";import {createRoot} from "react-dom/client";
import {Checkbox} from "./src/components/ui/checkbox";
import {RadioGroup} from "./src/components/ui/radio-group";
import {Stepper} from "./src/components/ui/stepper";
import {Select} from "./src/components/ui/select";
import {Progress} from "./src/components/ui/progress";
import {Spinner} from "./src/components/ui/spinner";
import {ChoiceField} from "./src/components/ui/choice-field";
import {GlassCircle,GlassCapsule,GlassItem,GlassToolbar} from "./src/components/Glass";
import {OverlayPortalContext} from "./src/components/ui/overlay-portal";
function Fixture(){
 const [check,setCheck]=useState(false),[radio,setRadio]=useState("a"),[number,setNumber]=useState(1),[select,setSelect]=useState("a"),[plain,setPlain]=useState("a"),[literal,setLiteral]=useState(""),[checked,setChecked]=useState(new Set()),[multi,setMulti]=useState(""),[host,setHost]=useState(null);
 const events=useRef({action:0,pick:0,submit:0,circle:0,item:0,toolbar:0});
 window.fixture={read:()=>({check,radio,number,select,plain,literal,checked:[...checked]}),events:events.current,open:()=>host.showModal()};
 const options=[{id:"a",label:"Alpha"},{id:"b",label:"Beta",terms:"second"}];
 return <main style={{padding:20,display:"grid",gap:12,width:"min(500px,90vw)"}}>
  <Checkbox aria-label="Check" checked={check} onCheckedChange={setCheck}/>
  <Checkbox aria-label="Mixed" indeterminate/>
  <RadioGroup aria-label="Radio" value={radio} onValueChange={setRadio} items={[{value:"a",label:"Radio A"},{value:"b",label:"Radio B"}]}/>
  <Stepper aria-label="Number" value={number} onValueChange={setNumber} min={0} max={2}/>
  <Select aria-label="Select" value={select} onValueChange={setSelect} items={[{value:"a",label:"Select A"},{value:"b",label:"Select B"}]}/>
  <Progress aria-label="Known progress" value={45} max={100}/><Progress aria-label="Unknown progress"/><Spinner aria-label="Loading"/>
  <GlassCircle aria-label="Circle" tip={false} onClick={()=>events.current.circle++}><svg viewBox="0 0 24 24"><path d="M6 12h12"/></svg></GlassCircle>
  <GlassCapsule><GlassItem aria-label="Item" tip={false} onClick={()=>events.current.item++}><svg viewBox="0 0 24 24"><path d="M6 12h12"/></svg></GlassItem></GlassCapsule>
  <GlassToolbar aria-label="Tools" items={[[{label:"Toolbar act",onSelect:()=>events.current.toolbar++}]]}/>
  <ChoiceField presentation="plain" label="Entity" selected={plain} value={options.find(o=>o.id===plain).label} options={options} onPick={id=>{events.current.pick++;setPlain(id)}} onSubmit={()=>events.current.submit++}/>
  <ChoiceField label="Literal" value={literal} onInput={setLiteral} options={[{id:"rich",label:"Rich",icon:<svg viewBox="0 0 24 24"/>}]} onPick={setLiteral} actions={[{id:"act",label:"Action",run:()=>events.current.action++}]}/>
  <ChoiceField label="Multiple" value="Choose" checked={checked} keepOpenOnPick options={options} onPick={id=>setChecked(now=>{const next=new Set(now);next.has(id)?next.delete(id):next.add(id);return next})}/>
  <ChoiceField label="Multiline" value={multi} onInput={setMulti} multiline options={[]} onPick={()=>{}}/>
  <dialog ref={setHost}><OverlayPortalContext.Provider value={host}><ChoiceField label="Dialog choice" value="" options={[{id:"d",label:"Dialog row",icon:<svg viewBox="0 0 24 24"/>}]} onPick={()=>{}}/></OverlayPortalContext.Provider></dialog>
 </main>
}createRoot(document.getElementById("root")).render(<Fixture/>);
`;
const built=await build({stdin:{contents:fixture,resolveDir:gui,loader:"tsx"},bundle:true,format:"iife",write:false,alias:{"@":path.join(gui,"src")},jsx:"automatic"});
writeFileSync(path.join(artifacts,"composites.js"),built.outputFiles[0].text);
const browser=await chromium.launch({executablePath:process.env.CHROME ?? "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",headless:true});
const errors=[];
try {
 for(const mobile of [false,true]){
  const page=await browser.newPage({viewport:mobile?{width:390,height:844}:{width:900,height:1200},hasTouch:mobile,isMobile:mobile});
  page.on("pageerror",error=>errors.push(error.message));
  await page.setContent('<html data-theme="dark"><body style="margin:0;background:#101010;color:white"><div id="root"></div></body></html>');
  await page.addScriptTag({content:built.outputFiles[0].text});await page.waitForFunction(()=>window.fixture);
  await page.getByRole("checkbox",{name:"Check",exact:true}).check();assert.equal(await page.evaluate(()=>fixture.read().check),true);
  assert(await page.getByRole("checkbox",{name:"Mixed"}).evaluate(el=>el.indeterminate));
  await page.getByRole("radio",{name:"Radio B"}).check();assert.equal(await page.evaluate(()=>fixture.read().radio),"b");
  await page.getByRole("group",{name:"Number",exact:true}).getByRole("button",{name:"Increase"}).click();assert.equal(await page.evaluate(()=>fixture.read().number),2,"pointer stepping fires once");
  assert.equal(await page.getByRole("group",{name:"Number",exact:true}).getByRole("button",{name:"Increase"}).getAttribute("aria-disabled"),"true");
  await page.getByRole("combobox",{name:"Select",exact:true}).selectOption("b");assert.equal(await page.evaluate(()=>fixture.read().select),"b");
  assert.equal(await page.getByRole("progressbar",{name:"Known progress",exact:true}).getAttribute("aria-valuenow"),"45");
  assert.equal(await page.getByRole("progressbar",{name:"Unknown progress",exact:true}).getAttribute("data-indeterminate"),"");
  assert(await page.locator(".lg-spinner").count()>0);
  for(const [name,event] of [["Circle","circle"],["Item","item"],["Toolbar act","toolbar"]]){await page.getByRole("button",{name,exact:true}).click();assert.equal(await page.evaluate(key=>fixture.events[key],event),1);}
  const entity=page.getByRole("combobox",{name:"Entity",exact:true});await entity.fill("second");await entity.press("Enter");
  await page.waitForFunction(()=>fixture.read().plain==="b");assert.equal(await entity.inputValue(),"Beta");assert.equal(await page.evaluate(()=>fixture.events.pick),1);
  await entity.press("Control+Enter");assert.equal(await page.evaluate(()=>fixture.events.submit),1);
  const literal=page.getByRole("combobox",{name:"Literal",exact:true});await literal.fill("literal text");await literal.press("Tab");assert.equal(await page.evaluate(()=>fixture.read().literal),"literal text","literal fields never reset to selected labels");
  await literal.click();await page.getByRole("option",{name:"Action",exact:true}).click();assert.equal(await page.evaluate(()=>fixture.events.action),1);
  await page.getByRole("combobox",{name:"Multiple",exact:true}).click();await page.getByRole("listbox",{name:"Multiple",exact:true}).getByRole("option",{name:"Beta",exact:true}).click();assert.deepEqual(await page.evaluate(()=>fixture.read().checked),["b"]);assert.equal(await page.getByRole("combobox",{name:"Multiple",exact:true}).getAttribute("aria-expanded"),"true");
  const multiline=page.getByRole("combobox",{name:"Multiline",exact:true});await multiline.fill("line one\nline two\nline three");assert(await multiline.evaluate(el=>el.clientHeight>=el.scrollHeight-2));
  await multiline.press("Escape");await page.evaluate(()=>fixture.open());await page.getByRole("combobox",{name:"Dialog choice",exact:true}).click();
  assert(await page.locator("dialog [role=listbox]").count()>0,"rich choices portal into owning native dialog");await page.getByRole("option",{name:"Dialog row",exact:true}).click();
  await page.screenshot({path:path.join(artifacts,mobile?"composites-mobile.png":"composites-desktop.png")});await page.close();
 }
 assert.deepEqual(errors,[]);
 console.log("Glisse composites: checkbox/radio/stepper/select/progress/spinner, glass controls/toolbar, plain entity and rich literal/multi/action/multiline choices, native dialog portal passed on desktop and touch.");
} finally {await browser.close()}
