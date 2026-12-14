/** The guard confirms a destination before its heavier content transition.
 * This store wakes only navigation controls; the SDK still owns the lens. */
export function navigationSelection(actual:string|null|undefined,pending:{from:string|null;next:string}|null){
 return pending&&(actual===pending.from||actual===pending.next)?pending.next:actual;
}
export class NavigationFeedback {
 private pending:{from:string|null;next:string}|null=null;
 private listeners=new Set<()=>void>();
 subscribe=(listener:()=>void)=>{this.listeners.add(listener);return()=>{this.listeners.delete(listener)}};
 snapshot=()=>this.pending;
 isCurrent(actual:string|null,key:string){return actual===key&&navigationSelection(actual,this.pending)===key;}
 confirm(from:string|null,next:string){this.pending={from,next};for(const listener of this.listeners)listener();}
 settle(actual:string|null){if(this.pending&&(actual===this.pending.next||actual!==this.pending.from)){this.pending=null;for(const listener of this.listeners)listener();}}
}
