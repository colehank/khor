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
  await navigation.locator(`[data-more-open="${key}"]:not([inert] *)`).click();
  await page.locator(`[data-more-page="${key}"]:visible`).waitFor();
 };
 try {
  await page.goto(`http://127.0.0.1:${port}/?scene=devices&data=fixture&environment=${encodeURIComponent(JSON.stringify(environment))}`);
  await page.locator('[data-nav-more]:visible,[data-rail-more]:visible').first().click();
  await page.locator('[data-nav-more-page]:visible').click();
  const navigation=page.locator('[data-settings-navigation]:visible');await navigation.waitFor();
  assert.equal(await navigation.locator(':scope > .lg-toolbar-group').count(),3,'Three genuine ToolbarItem arrays render SDK shared glass groups');
  assert.equal(await page.locator('[data-more-list]').count(),0,'Category navigation has no duplicate sidebar/list');
  assert.equal(await page.locator('[data-app-sidebar]:not([aria-hidden=true])').count(),0,'Settings use the main content width');
  const current=()=>navigation.locator('.lg-toolbar-item[aria-pressed=true]:not([inert] *)');
  assert.equal(await current().count(),1,'Both faces restore one active category on entry');
  evidence.navigation=await navigation.evaluate(root=>{
   root.__settingsIdentity='retained';
   const viewport=root.parentElement,rect=viewport.getBoundingClientRect();
   const buttons=[...root.querySelectorAll(':scope > .lg-toolbar-group > .lg-toolbar-item')];
   return {left:rect.left,right:rect.right,visible:viewport.clientWidth,scroll:viewport.scrollWidth,items:buttons.length,groups:root.children.length,ink:buttons.map(button=>({selected:button.getAttribute('aria-pressed'),icon:getComputedStyle(button.querySelector('svg')).color,text:getComputedStyle(button).color}))};
  });
  assert.equal(evidence.navigation.items,8);
  const selectedInk=evidence.navigation.ink.find(item=>item.selected==='true');
  assert(evidence.navigation.ink.filter(item=>item.selected==='false').every(item=>item.icon!==selectedInk.icon&&item.text===selectedInk.text),'Only the selected icon takes brand ink; labels remain neutral');
  await pick('workspace');await pick('workspace');assert.equal(await current().count(),1,'Pressing the current category never deselects it');
  const workspace=navigation.locator('[data-more-open="workspace"]:not([inert] *)').locator('..');
  await workspace.focus();await page.keyboard.press('ArrowRight');
  assert(await navigation.locator('[data-more-open="appearance"]:not([inert] *)').locator('..').evaluate(node=>node===document.activeElement),'The SDK Toolbar owns arrow-key traversal');
  await page.keyboard.press('Enter');await page.locator('[data-more-page="appearance"]').waitFor();
  assert.equal(await navigation.evaluate(root=>root.__settingsIdentity),'retained','Changing categories retains the Toolbar DOM, focus and horizontal scroll owner');
  await back();await page.locator('[data-settings-shell]').waitFor({state:'detached'});
  await page.locator('[data-nav-more]:visible,[data-rail-more]:visible').first().click();await page.locator('[data-nav-more-page]:visible').click();
  await page.locator('[data-more-page="appearance"]').waitFor();
  await page.waitForTimeout(350);await page.screenshot({path:path.join(report,name+'-navigation.png')});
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
  await keys.locator('[data-key-entry-name]').fill('Unsaved shortcut');
  await navigation.locator('[data-more-open="workspace"]:not([inert] *)').click();
  const guard=page.locator('[data-task-discard]:visible');await guard.waitFor();
  await guard.getByRole('button',{name:'继续编辑',exact:true}).click();await guard.waitFor({state:'hidden'});await page.waitForFunction(()=>!document.querySelector('dialog[open]'));
  assert.equal(await keys.locator('[data-key-entry-name]').inputValue(),'Unsaved shortcut','Cancelling a category switch preserves the draft');
  await back();
  const discard=page.locator('[data-task-discard]:visible');await discard.waitFor();
  await discard.getByRole('button',{name:'不保存',exact:true}).click();await discard.waitFor({state:'hidden'});
  await page.waitForFunction(()=>!document.querySelector('dialog[open]'));
  await keys.locator('[data-key-row-add]').waitFor();assert.match(await keys.innerText(),/Lab shortcut/);assert(!/Unsaved shortcut/.test(await keys.innerText()));
  await page.screenshot({path:path.join(report,name+'-keys.png')});
  await keys.locator('[data-key-row-edit]').filter({hasText:'Lab shortcut'}).click();
  await keys.locator('[data-key-entry-name]').fill('Discard on category switch');
  await navigation.locator('[data-more-open="workspace"]:not([inert] *)').click();
  await discard.waitFor();await discard.getByRole('button',{name:'不保存',exact:true}).click();
  await page.locator('[data-more-page="workspace"]').waitFor();
  await pick('session');await page.locator('[data-setting-row-name="term-key-row"]').click();
  await keys.locator('[data-key-row-add]').waitFor();assert.match(await keys.innerText(),/Lab shortcut/);
  await page.keyboard.press('Escape');await page.locator('[data-setting-row-name="term-key-row"]').waitFor();
  await pick('about');
  assert.match(await page.locator('[data-more-page="about"]').innerText(),/Khor 数据目录/);
  await page.screenshot({path:path.join(report,name+'-about.png')});
  await pick('store');
  const store=page.locator('[data-store]:visible');await store.waitFor();
  const devices=await api('devices');const here=devices.find(device=>device.me);assert(here);
  assert.equal(await store.getAttribute('data-store-machine'),here.name,'Storage is this installation, even when other devices exist');
  assert.equal(await store.locator('[data-store-machine-pick]').count(),0,'Remote machines are browsed elsewhere');
  evidence.store={machine:here.name,deviceCount:devices.length};
  const search=store.locator('[data-side-find-field]');await search.fill('filter');await search.press('Escape');assert.equal(await search.inputValue(),'','The search field handles Escape before settings navigation');assert(await page.locator('[data-settings-shell]').isVisible());
  if(mobile){
   await pick('about');await page.setViewportSize({width:320,height:900});
   await page.waitForFunction(()=>{const bar=document.querySelector('[data-settings-navigation-scroll]'),button=document.querySelector('[data-settings-navigation] > .lg-toolbar-group > [aria-pressed="true"]'),a=bar?.getBoundingClientRect(),b=button?.getBoundingClientRect();return a&&b&&b.left>=a.left-1&&b.right<=a.right+1;});
   assert(await page.locator('[data-more-fact="store-path"]').evaluate(node=>node.getBoundingClientRect().height<=parseFloat(getComputedStyle(node).lineHeight)*2),'The data folder cannot be squeezed into a character-per-line column');
   assert(await page.evaluate(()=>document.documentElement.scrollWidth<=innerWidth),'A small screen scrolls categories without widening the document');await page.screenshot({path:path.join(report,name+'-small.png')});
  }
  await back();await page.locator('[data-settings-shell]').waitFor({state:'detached'});
  if(!mobile)assert.equal(await page.locator('[data-app-sidebar]:visible').getAttribute('aria-hidden'),null,'Leaving settings restores the app sidebar');
 }catch(error){errors.push(String(error.stack??error));await page.screenshot({path:path.join(report,name+'-failure.png')}).catch(()=>{});}
 finally{await context.close();}
 return {name,evidence,errors,passed:errors.length===0};
}
