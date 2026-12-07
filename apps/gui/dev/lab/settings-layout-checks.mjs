import assert from 'node:assert/strict';
import path from 'node:path';

/** Real settings hierarchy, shared Toolbar and local-only storage. */
export async function checkSettingsLayout(browser,{port,report,width=1280,theme='dark',engine}) {
 const mobile=width<500,name=`settings-layout-${engine}-${width}-${theme}`;
 const context=await browser.newContext({viewport:{width,height:900},isMobile:mobile,hasTouch:mobile});
 const page=await context.newPage(),errors=[],evidence={};page.setDefaultTimeout(12000);
 page.on('pageerror',error=>errors.push(String(error.stack??error)));
 const environment={platform:mobile?'ios':'desktop',theme,material:'frost',opacity:60,background:theme,keyboard:0,safeTop:0,safeBottom:0};
 const back=()=>page.locator('[data-more-back]:visible').click();
 const api=command=>page.evaluate(async command=>(await fetch('/api/'+command,{method:'POST',body:'{}'})).json(),command);
 const pick=async key=>{
  const navigation=page.locator('[data-settings-navigation]:not([inert] *):visible');
  if(mobile&&await page.locator('[data-more-page]:not([inert] *):visible').count())await back();
  await navigation.locator(`[data-more-open="${key}"]`).click();
  await page.locator(`[data-more-page="${key}"]:visible`).waitFor();
 };
 try {
  await page.goto(`http://127.0.0.1:${port}/?scene=devices&data=fixture&environment=${encodeURIComponent(JSON.stringify(environment))}`);
  await page.locator('[data-nav-more]:visible,[data-rail-more]:visible').first().click();
  await page.locator('[data-nav-more-page]:visible').click();
  const navigation=page.locator('[data-settings-navigation]:visible');await navigation.waitFor();
  if(mobile){
   evidence.navigation=await navigation.locator('[data-more-open]').evaluateAll(rows=>rows.map(row=>{
    const box=row.getBoundingClientRect(),arrow=row.querySelector('svg:last-child').getBoundingClientRect(),card=row.closest('[data-settings-card]').getBoundingClientRect();
    return {key:row.dataset.moreOpen,inset:card.left,width:card.width,trail:box.right-arrow.right,height:box.height};
   }));
   assert(evidence.navigation.every(row=>row.inset>=20&&row.width<=width-40&&row.trail<=12),'Grouped settings keep a page inset and one trailing disclosure edge');
   await page.waitForTimeout(350);await page.screenshot({path:path.join(report,name+'-navigation.png')});
  }
  await pick('session');
  const section=page.locator('[data-more-page="session"]:visible');
  assert(await page.locator('[data-settings-toolbar].lg-toolbar:visible').count()>0,'Settings use the actual SDK Toolbar');
  await section.locator('[data-setting-row-name="term-key-row"]').click();
  const keys=page.locator('[data-key-row-settings]:visible');await keys.waitFor();
  assert.equal(await page.locator('dialog[open]').count(),0,'Settings editing stays in the same content pane');
  await keys.locator('[data-key-row-add]').click();await keys.locator('[data-key-entry-editor]').waitFor();
  evidence.editor=await keys.evaluate(node=>{const owner=node.closest('[data-more-page]'),body=owner.querySelector('[data-settings-scroll]'),form=node.querySelector('form');return {pane:owner.clientWidth,body:body.clientWidth,scroll:body.scrollWidth,column:node.clientWidth,form:form.getBoundingClientRect().width};});
  assert(evidence.editor.scroll<=evidence.editor.body+1&&Math.abs(evidence.editor.form-evidence.editor.column)<=1,'Key editor fills the shared reading column without horizontal overflow');
  await keys.locator('[data-skbtn="{Enter}"]').click();
  await keys.locator('[data-key-entry-name]').fill('Lab shortcut');
  await page.screenshot({path:path.join(report,name+'-editor.png')});
  const save=page.locator('[data-key-entry-save]:visible');await save.waitFor();assert(await save.isEnabled());await save.click();
  await keys.locator('[data-key-row-add]').waitFor();assert.match(await keys.innerText(),/Lab shortcut/);
  await keys.locator('[data-key-row-edit]').filter({hasText:'Lab shortcut'}).click();
  await keys.locator('[data-key-entry-name]').fill('Unsaved shortcut');await back();
  const discard=page.locator('[data-task-discard]:visible');await discard.waitFor();
  await discard.getByRole('button',{name:'不保存',exact:true}).click();await discard.waitFor({state:'hidden'});
  await page.waitForFunction(()=>!document.querySelector('dialog[open]'));
  await keys.locator('[data-key-row-add]').waitFor();assert.match(await keys.innerText(),/Lab shortcut/);assert(!/Unsaved shortcut/.test(await keys.innerText()));
  await page.screenshot({path:path.join(report,name+'-keys.png')});await page.keyboard.press('Escape');
  await page.locator('[data-setting-row-name="term-key-row"]').waitFor();
  await pick('about');
  assert.match(await page.locator('[data-more-page="about"]').innerText(),/Khor 数据目录/);
  await page.screenshot({path:path.join(report,name+'-about.png')});
  await pick('store');
  const store=page.locator('[data-store]:visible');await store.waitFor();
  const devices=await api('devices');const here=devices.find(device=>device.me);assert(here);
  assert.equal(await store.getAttribute('data-store-machine'),here.name,'Storage is this installation, even when other devices exist');
  assert.equal(await store.locator('[data-store-machine-pick]').count(),0,'Remote machines are browsed elsewhere');
  evidence.store={machine:here.name,deviceCount:devices.length};
 }catch(error){errors.push(String(error.stack??error));await page.screenshot({path:path.join(report,name+'-failure.png')}).catch(()=>{});}
 finally{await context.close();}
 return {name,evidence,errors,passed:errors.length===0};
}
