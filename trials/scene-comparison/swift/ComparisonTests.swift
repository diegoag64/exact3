import XCTest

final class ComparisonTests: XCTestCase {
    func state(_ app: XCUIApplication) -> [String:Any] {
        let element = app.staticTexts["evidence"]
        if !element.exists {XCTAssertTrue(element.waitForExistence(timeout:10))}
        return try! JSONSerialization.jsonObject(with:Data((element.value as! String).utf8)) as! [String:Any]
    }
    func wait(_ app: XCUIApplication, _ key: String, _ value: AnyHashable) {
        if (state(app)[key] as? AnyHashable) == value {return}
        let p = NSPredicate {_,_ in (self.state(app)[key] as? AnyHashable) == value}
        XCTAssertEqual(XCTWaiter.wait(for:[XCTNSPredicateExpectation(predicate:p,object:nil)],timeout:15),.completed,"\(key) != \(value): \(state(app))")
    }
    func tree(_ app: XCUIApplication) -> [String] {
        let roles: [XCUIElement.ElementType] = [.navigationBar,.button,.staticText,.cell,.textField,.table,.scrollBar]
        return app.descendants(matching:.any).matching(NSPredicate(format:
            "identifier != %@ AND elementType IN %@","evidence",roles.map {NSNumber(value:$0.rawValue)})
        ).allElementsBoundByIndex.map {"\($0.identifier)|\($0.elementType.rawValue)|\($0.label)"}
    }
    func attach(_ value: Any, name: String) {
        let data=try! JSONSerialization.data(withJSONObject:value,options:[.prettyPrinted,.sortedKeys])
        let attachment=XCTAttachment(data:data,uniformTypeIdentifier:"public.json")
        attachment.name=name; attachment.lifetime = .keepAlways; add(attachment)
    }
    let cancelCallbacks = ["gestureBegan","willShowList","interactionCancelled","gestureEnded","didShowDetail"]
    let completeCallbacks = ["gestureBegan","willShowList","interactionCompleted","gestureEnded","didShowList","postBack","applyBack"]
    func traceMatches(_ state: [String:Any], _ callbacks: [String]) -> Bool {
        let trace=state["navigation"] as! [[String:Any]]
        return trace.map {$0["callback"] as! String} == callbacks && trace.allSatisfy {
            let callback=$0["callback"] as! String
            let engine=["didShowDetail","didShowList","postBack","applyBack"].contains(callback)
            return $0["owner"] as? String == (engine ? "engine" : "platform") &&
                $0["url"] as? String == (callback == "applyBack" ? "/" : "/notes/1")
        }
    }
    func cancellationMatches(_ state: [String:Any], revision: Int, text: String) -> Bool {
        state["url"] as? String == "/notes/1" && state["depth"] as? Int == 2 &&
        state["engine"] as? String == text && state["revision"] as? Int == revision &&
        state["completed"] as? Int == 0 && traceMatches(state,cancelCallbacks)
    }
    func detailMatches(_ tree: [String]) -> Bool {
        tree.filter {$0.hasPrefix("title|") || $0.hasPrefix("save|")} ==
            ["title|\(XCUIElement.ElementType.textField.rawValue)|Title","save|\(XCUIElement.ElementType.button.rawValue)|Save"]
    }
    func edge(_ app: XCUIApplication, cancel: Bool) {
        let start=app.coordinate(withNormalizedOffset:CGVector(dx:0.005,dy:0.45))
        let end=app.coordinate(withNormalizedOffset:CGVector(dx:cancel ? 0.42 : 0.995,dy:0.45))
        start.press(forDuration:0.1,thenDragTo:end,withVelocity:cancel ? .slow : .fast,thenHoldForDuration:cancel ? 0.6 : 0)
    }
    func testSeedRefusals() {
        continueAfterFailure = false
        var refusals: [[String:Any]] = []
        for way in ["scene","projection"] {
            for seed in ["--seed-cancel-back","--seed-ax-order"] {
                let app=XCUIApplication(bundleIdentifier:"org.exact.trial.\(way)")
                app.launchArguments=[seed]; app.launch(); wait(app,"url","/")
                app.cells["row-1"].tap(); wait(app,"url","/notes/1")
                if seed == "--seed-cancel-back" {
                    let before=state(app)
                    edge(app,cancel:true); wait(app,"cancelled",1); wait(app,"url","/")
                    let observed=state(app)
                    XCTAssertFalse(cancellationMatches(observed,revision:before["revision"] as! Int,text:before["engine"] as! String))
                    refusals.append(["way":way,"seed":seed,"refused":true,"observed":observed])
                } else {
                    let observed=tree(app)
                    XCTAssertFalse(detailMatches(observed))
                    refusals.append(["way":way,"seed":seed,"refused":true,"observed":observed])
                }
                app.terminate()
            }
        }
        attach(refusals,name:"seed-refusals")
    }
    func testInterleavedComparison() {
        continueAfterFailure = false
        var trees: [String:[String]] = [:]
        var readings: [String:Any] = [:]
        for i in 0..<15 {
            for way in ["scene","projection"] {
                let app = XCUIApplication(bundleIdentifier:"org.exact.trial.\(way)")
                app.launch()
                wait(app,"url","/")
                if i == 0 {
                    let t = tree(app)
                    XCTAssertEqual(t.filter {$0.hasPrefix("row-")}.count,40)
                    if let prior=trees["list"] {XCTAssertEqual(prior,t)} else {trees["list"]=t}
                    app.tables["notes"].swipeUp()
                    wait(app,"scroll",true)
                    app.tables["notes"].swipeDown()
                }
                let row=app.cells["row-1"]
                XCTAssertTrue(row.waitForExistence(timeout:10)); row.tap()
                wait(app,"url","/notes/1")
                let detailRetained=state(app)["retained"] as! Int
                let field=app.textFields["title"]
                XCTAssertTrue(field.waitForExistence(timeout:10))
                if i == 0 {
                    let t=tree(app)
                    XCTAssertTrue(detailMatches(t))
                    if let prior=trees["detail"] {XCTAssertEqual(prior,t)} else {trees["detail"]=t}
                }
                field.tap(); wait(app,"focused",true)
                app.buttons["Compose"].tap()
                wait(app,"engine","にほん"); wait(app,"marked",true)
                XCTAssertEqual(field.value as? String,"にほん")
                app.buttons["Commit"].tap()
                wait(app,"engine","日本"); wait(app,"marked",false)
                XCTAssertEqual(field.value as? String,"日本")
                app.buttons["Key"].tap(); wait(app,"engine","x")
                app.buttons["save"].tap(); wait(app,"focused",false)
                if i == 0 {
                    let before=state(app)
                    edge(app,cancel:true)
                    wait(app,"cancelled",1)
                    wait(app,"url","/notes/1")
                    XCTAssertTrue(field.exists)
                    let cancelled=state(app)
                    XCTAssertEqual(field.value as? String,"x")
                    XCTAssertEqual(cancelled["completed"] as? Int,0)
                    XCTAssertEqual(cancelled["depth"] as? Int,2)
                    XCTAssertTrue(cancellationMatches(cancelled,revision:before["revision"] as! Int,text:"x"),"\(cancelled)")
                    attach(cancelled,name:"cancel-\(way)")
                }
                edge(app,cancel:false)
                wait(app,"url","/")
                let s=state(app)
                XCTAssertTrue(traceMatches(s,(i == 0 ? cancelCallbacks : []) + completeCallbacks),"\(s)")
                if i == 0 {attach(s,name:"complete-\(way)")}
                XCTAssertEqual(s["disagreement"] as? Int,0)
                XCTAssertEqual(s["checked"] as? Int,3)
                XCTAssertGreaterThan(s["began"] as! Int,0)
                var samples=(readings[way] as? [[String:Any]]) ?? []
                samples.append(s.merging(["detailRetained":detailRetained,"listRetained":s["retained"]!]) {_,new in new}); readings[way]=samples
                app.terminate()
            }
        }
        let data=try! JSONSerialization.data(withJSONObject:["readings":readings,"trees":trees],options:[.prettyPrinted,.sortedKeys])
        let attachment=XCTAttachment(data:data,uniformTypeIdentifier:"public.json")
        attachment.name="comparison.json"; attachment.lifetime = .keepAlways
        add(attachment)
    }
}
