import UIKit
extension SessionView {
    func nativeInput(_ id: UInt32,_ kind:SceneNativeEvent,request:UInt64=0,value:String="") {
        guard let s=snapshot,let node=s.node(id) else {return}
        nativeInput(ExactSceneTarget(revision:s.header.revision,node:id,generation:node.generation),kind,request:request,value:value)
    }
    func nativeInput(_ aimed:ExactSceneTarget,_ kind:SceneNativeEvent,request:UInt64=0,value:String="") {
        guard let session=session else {return}
        var target=aimed
#if DEVELOPMENT
        if seeded("stale-generation-accepted"),let generation=snapshot?.node(target.node)?.generation {target.generation=generation}
#endif
        let bytes=Array(value.utf8)
        if !bytes.withUnsafeBufferPointer({exact_session_native(session,&target,kind.rawValue,request,$0.baseAddress,$0.count)}) {refuse(sessionError());return}
#if RESIDENT
        hostWitness.delivered()
#endif
        runPosted()
    }
}
