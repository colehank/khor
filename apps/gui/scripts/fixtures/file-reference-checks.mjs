import assert from 'node:assert/strict';

/** Both real composers use the same bounded listing and attachment owner. */
export async function fileReferenceChecks(page, input, {machine, root, screenshot}) {
 await page.evaluate(({root})=>{
  const original=window.fetch, folder=root||'/isolated/project';
  window.__fileReferences={calls:[],sends:[],copies:[],folder};
  window.__restoreFileReferences=()=>{window.fetch=original;};
  window.fetch=async(input,init)=>{
   const request=new Request(input,init),command=new URL(request.url).pathname.split('/').at(-1);
   const body=request.method==='POST'?await request.clone().json().catch(()=>({})):{};
   const probe=window.__fileReferences;
   if(command==='ls'){
    probe.calls.push(body);
    if(body.path.endsWith('/denied'))return Response.json('目录无法读取',{status:403});
    if(body.path.endsWith('/slow'))await new Promise(resolve=>{window.__releaseFileReference=resolve;});
    const entries=body.path.endsWith('/src')?[['code.ts',false],['tools',true]]:body.path.endsWith('/tools')?[]:body.path.endsWith('/My folder')?[['inside.md',false]]:body.path.endsWith('/slow')?[['stale.txt',false]]:[['src',true],['README.md',false],['My note.md',false],['denied',true],['slow',true],['My folder',true],...Array.from({length:70},(_,i)=>['extra-'+i+'.txt',false])];
    return Response.json({path:body.path||folder,entries:entries.map(([name,dir])=>({name,dir,size:dir?0:24,at_ms:0,from:null,received_ms:null})),truncated:false});
   }
   if(command==='chat_put_paths'||command==='pull_file'||command==='khor_agent'&&body.action==='put_paths')probe.copies.push({command,body});
   const response=await original(input,init);
   if(command==='chat_say'||command==='khor_agent'&&body.action==='prompt')probe.sends.push({ok:response.ok,body:command==='chat_say'?body:body.payload});
   return response;
  };
 },{root});
 const menu=page.locator('[data-file-reference-menu]'),chip=page.locator('[data-composer-attachment-count]');
 const option=name=>menu.getByRole('option').filter({hasText:name.split('/').filter(Boolean).at(-1)});
 await input.fill('@');await option('README.md').waitFor();assert.equal(await menu.getAttribute('aria-label'),'文件 · Khor');
 const rows=await menu.locator('[data-file-reference-row]').evaluateAll(rows=>rows.map(row=>({text:row.innerText,height:row.getBoundingClientRect().height,expected:parseFloat(getComputedStyle(row).getPropertyValue('--tree-row')),icon:row.querySelector('svg')?.getBoundingClientRect().width,font:getComputedStyle(row).fontSize})));
 assert(rows.every(row=>!row.text.includes('\n')&&Math.abs(row.height-row.expected)<1),'file suggestions share compact single-line tree rows: '+JSON.stringify(rows.slice(0,5)));
 assert(rows.every(row=>Math.abs(row.icon-rows[0].icon)<1),'folder and file icons share one size: '+JSON.stringify(rows.slice(0,5)));
 assert.equal(rows[0].text,'src');assert.equal(rows[1].text,'README.md');
 assert.equal(await menu.getByRole('option').count(),50,'visible candidates are capped');assert((await menu.innerText()).includes('继续输入路径筛选'));
 const originalViewport=page.viewportSize();await page.setViewportSize({width:originalViewport.width,height:420});
 const smallBounds=await menu.boundingBox();assert(smallBounds&&smallBounds.y>=0&&smallBounds.y+smallBounds.height<=420,'long suggestions fit the short viewport');
 await page.screenshot({path:screenshot.replace('.png','-short.png')});await page.setViewportSize(originalViewport);
 let probe=await page.evaluate(()=>window.__fileReferences);assert.equal(probe.calls.length,1,'one parent listing');assert.equal(probe.calls[0].machine,machine);assert.equal(probe.calls[0].path,root);
 const folder=probe.folder;
 await input.press('Tab');await option('code.ts').waitFor();assert.equal(await input.inputValue(),'@src/');assert.equal(await chip.count(),0,'Tab enters a directory without attaching it');
 await input.press('ArrowDown');await input.press('Tab');await menu.getByRole('status').filter({hasText:'没有匹配'}).waitFor();assert.equal(await input.inputValue(),'@src/tools/');
 await input.press('Shift+Tab');await option('code.ts').waitFor();assert.equal(await input.inputValue(),'@src/');
 await input.press('Shift+Tab');await option('README.md').waitFor();assert.equal(await input.inputValue(),'@');
 const touch=await page.evaluate(()=>matchMedia('(pointer:coarse)').matches);
 const activate=async button=>touch?button.tap():button.click();
 await activate(menu.locator('[data-file-reference-enter]').first());await option('code.ts').waitFor();assert.equal(await input.inputValue(),'@src/');
 await activate(menu.locator('[data-file-reference-up]'));await option('README.md').waitFor();assert.equal(await input.inputValue(),'@');assert.equal(await chip.count(),0,'directory arrow and back do not attach');
 await input.fill('@My');await option('My folder').waitFor();await input.press('ArrowDown');await input.press('Tab');await option('inside.md').waitFor();
 assert.equal(await input.inputValue(),'@"My folder/"');assert.equal(await input.evaluate(el=>el.value[el.selectionStart]),'"','caret stays inside a quoted path');
 await input.press('Shift+Tab');await option('README.md').waitFor();assert.equal(await input.inputValue(),'@');
 const beforeReopen=(await page.evaluate(()=>window.__fileReferences.calls)).length;
 await page.mouse.click(1,300);await menu.waitFor({state:'detached'});assert.equal(await input.inputValue(),'@');
 await input.focus();await option('README.md').waitFor();await page.waitForFunction(count=>window.__fileReferences.calls.length===count,beforeReopen+1);
 await input.fill('@R');await option('README.md').waitFor();await input.fill('@REA');await option('README.md').waitFor();
 assert.equal((await page.evaluate(()=>window.__fileReferences.calls)).length,beforeReopen+1,'leaf filtering reuses the directory after reopening');
 await input.fill('看 @src/co 后文');await input.evaluate(el=>el.setSelectionRange(8,8));await input.press('ArrowRight');await option('src/code.ts').waitFor();
 const bounds=await menu.boundingBox(),width=page.viewportSize().width;assert(bounds&&bounds.x>=0&&bounds.y>=0&&bounds.x+bounds.width<=width+1);
 await page.screenshot({path:screenshot});await option('src/code.ts').click();assert.equal(await input.inputValue(),'看 src/code.ts 后文');assert.equal(await input.evaluate(el=>el.selectionStart),14);
 assert.equal(await chip.getAttribute('data-composer-attachment-count'),'1');assert.equal((await page.evaluate(()=>window.__fileReferences.sends)).length,0);
 await input.fill('看 @src 后文');await input.evaluate(el=>el.setSelectionRange(5,5));await input.press('ArrowRight');await option('src').waitFor();await input.press('Tab');await option('code.ts').waitFor();
 assert.equal(await input.inputValue(),'看 @src/ 后文');assert.equal(await input.evaluate(el=>el.selectionStart),7);
 await input.press('Shift+Tab');await option('README.md').waitFor();assert.equal(await input.inputValue(),'看 @ 后文');assert.equal(await chip.getAttribute('data-composer-attachment-count'),'1');
 await input.fill('@src/co');await option('src/code.ts').waitFor();await input.press('Tab');assert.equal(await chip.getAttribute('data-composer-attachment-count'),'1','same source is not duplicated');
 await input.fill('@src');await option('src/').waitFor();await input.press('Enter');assert.equal(await chip.getAttribute('data-composer-attachment-count'),'1','parent folder replaces its selected child');
 await input.fill('@README');await option('README.md').waitFor();await option('README.md').click();assert.equal(await chip.getAttribute('data-composer-attachment-count'),'2');
 await input.fill('@"My no');await option('My note.md').waitFor();await input.press('Tab');assert.equal(await input.inputValue(),'"My note.md" ');assert.equal(await chip.getAttribute('data-composer-attachment-count'),'3');
 await input.fill('@slow/');await page.waitForFunction(()=>typeof window.__releaseFileReference==='function');
 await input.fill('@src/co');await option('src/code.ts').waitFor();await page.evaluate(()=>window.__releaseFileReference());await page.evaluate(()=>new Promise(requestAnimationFrame));assert.equal(await menu.getByRole('option').count(),1);assert(!(await menu.innerText()).includes('stale.txt'),'late parent result must not replace the current query');
 await input.fill('@denied/');await menu.getByRole('status').filter({hasText:'目录无法读取'}).waitFor();await input.press('Shift+Tab');await option('README.md').waitFor();assert.equal(await input.inputValue(),'@');
 await input.fill('@denied/');await menu.getByRole('status').filter({hasText:'目录无法读取'}).waitFor();await input.press('Escape');await menu.waitFor({state:'detached'});assert.equal(await input.inputValue(),'@denied/');
 await input.press('Tab');assert(!(await input.evaluate(el=>el===document.activeElement)),'closed menu leaves Tab to ordinary focus navigation');
 await input.fill('@/');await option('README.md').waitFor();assert.equal(await menu.locator('[data-file-reference-up]').count(),0);
 await input.press('Shift+Tab');assert(!(await input.evaluate(el=>el===document.activeElement)),'root restores ordinary Shift+Tab focus navigation');await menu.waitFor({state:'detached'});
 await input.fill('@browser');await menu.getByRole('status').filter({hasText:'没有匹配'}).waitFor();assert.equal(await input.inputValue(),'@browser');assert.equal(await chip.getAttribute('data-composer-attachment-count'),'3');
 assert.equal((await page.evaluate(()=>window.__fileReferences.sends)).length,0,'no candidate action submits the draft');
 await input.press('Enter');await page.waitForFunction(()=>window.__fileReferences.sends.length>0);
 probe=await page.evaluate(()=>window.__fileReferences);const sent=probe.sends.at(-1);assert(sent.ok);assert(sent.body.text.includes('@browser'),'unselected text reaches the ordinary sender unchanged');
 for(const path of ['/src','/README.md','/My note.md'])assert(sent.body.text.includes(folder+path),'selected source path travels through attachments');
 assert.deepEqual(probe.copies,[],'same-machine sources remain references; selection does not copy a directory');
 await page.evaluate(()=>window.__restoreFileReferences());
 return {machine,root,listingRequests:probe.calls.length,files:3,ordinaryPrompt:true};
}
