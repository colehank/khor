import assert from 'node:assert/strict';
import {writeFile} from 'node:fs/promises';
import {join} from 'node:path';
import {setTimeout as delay} from 'node:timers/promises';
import {checkInstalledControl} from './performance.mjs';

// Keep failures independent so a frame gap in a wide window cannot hide
// a separate layout or selection issue on a narrow one.
export async function checkNavigation(page,{out,build,resize}){
    const results=[];
    async function check(name, selector, view){
        const result={name,view,passed:false};
        results.push(result);
        try{
            result.checks=await checkInstalledControl(page,{out,build:{...build,...view},name,selector});
            result.passed=true;
        }catch(error){
            result.error=error.code??error.name;
            result.at=String(error.stack).split('\n').filter(s=>/^\s*at .*installed-gui[/\\]/.test(s))
                .slice(0,3).map(s=>s.split(/installed-gui[/\\]/).pop().replace(/[^a-z0-9.:-]/gi,''));
        }
    }
    for(const [size,width,nav] of [['wide',1200,'[data-landing-strip]'],['narrow',430,'[data-float-nav]']]){
        const outer=await resize(width,740);
        await page.locator(nav).filter({visible:true}).first().waitFor();
        await delay(600);
        const view={...outer,...await page.evaluate(()=>({width:innerWidth,height:innerHeight,dpr:devicePixelRatio}))};
        assert(size==='wide'?view.width>=900:view.width<600,'native resize did not reach requested layout');
        await check(size+'-main',nav,view);
        const sessions=page.locator(nav+' [data-landing="sessions"]:visible').first();
        if(await sessions.getAttribute('data-on')!=='true')await sessions.click();
        for(const [key,header] of [['import','[data-import-header]'],['new','[data-new-session-header]']]){
            await page.locator('[data-pane-new]:visible').first().click();
            await page.locator('[data-new-item="'+key+'"]:visible').click();
            const head=page.locator(header).filter({visible:true}).first();
            await head.waitFor();
            await check(size+'-'+key,header+' [data-segmented]',view);
            await head.getByRole('button',{name:/^返回$|^Back$/}).click();
            await head.waitFor({state:'hidden'});
        }
        await writeFile(join(out,'navigation.json'),JSON.stringify(results,null,2));
    }
    assert(results.length===6 && results.every(row=>row.passed),'one or more motion checks failed');
}
