import UIKit
extension SessionView {
    @discardableResult func nativeInput(_ id: UInt32,_ kind:SceneNativeEvent,request:UInt64=0,value:String="") -> Bool {
        guard let s=snapshot,let node=s.node(id) else {return false}
        return nativeInput(ExactSceneTarget(revision:s.header.revision,node:id,generation:node.generation),kind,request:request,value:value)
    }
    @discardableResult func nativeInput(_ aimed:ExactSceneTarget,_ kind:SceneNativeEvent,request:UInt64=0,value:String="") -> Bool {
        guard let session=session else {return false}
        var target=aimed
#if DEVELOPMENT
        if seeded("stale-generation-accepted"),let generation=snapshot?.node(target.node)?.generation {target.generation=generation}
#endif
        let bytes=Array(value.utf8)
        if !bytes.withUnsafeBufferPointer({exact_session_native(session,&target,kind.rawValue,request,$0.baseAddress,$0.count)}) {refuse(sessionError());return false}
#if RESIDENT
        hostWitness.delivered()
#endif
        runPosted()
        return true
    }
}
