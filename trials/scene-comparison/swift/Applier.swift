import UIKit

final class Applier: UINavigationController, UITableViewDataSource, UITableViewDelegate, UITextFieldDelegate, UINavigationControllerDelegate {
    let worker = Worker()
    var store: Store?
    let list = UIViewController()
    let detail = UIViewController()
    let table = UITableView(frame: .zero, style: .plain)
    let field = UITextField()
    let save = UIButton(type: .system)
    let status = UILabel()
    var samples: [String: [Double]] = [:]
    var pendingMain = 0.0
    var gestureBegan = 0
    var gestureCancelled = 0
    var gestureCompleted = 0
    var navigationTrace: [[String:Any]] = []
    var navigationOwner = "engine"
    var turnsChecked = 0
    var disagreement = 0
    var scrollObserved = false
    var liveEditing = false
    var textScheduled = false
    #if TESTING
    var smoke: Smoke?
    #endif

    override func viewDidLoad() {
        super.viewDidLoad()
        delegate = self
        view.backgroundColor = .systemBackground
        list.title = "Notes"
        list.navigationItem.backButtonTitle = "Back"
        detail.title = "Note"
        detail.view.backgroundColor = .systemBackground
        table.dataSource = self; table.delegate = self
        table.accessibilityIdentifier = "notes"
        list.view.addSubview(table)
        field.borderStyle = .roundedRect
        field.delegate = self
        field.accessibilityIdentifier = "title"
        field.addTarget(self, action: #selector(changed), for: .editingChanged)
        save.accessibilityIdentifier = "save"
        save.addTarget(self, action: #selector(saved), for: .touchUpInside)
        detail.view.addSubview(field); detail.view.addSubview(save)
        status.accessibilityIdentifier = "evidence"
        status.isAccessibilityElement = true
        status.font = .systemFont(ofSize: 8)
        status.numberOfLines = 0
        view.addSubview(status)
        setViewControllers([list], animated: false)
        interactivePopGestureRecognizer?.addTarget(self, action: #selector(gesture(_:)))
        #if TESTING
        field.inputView = TrialInputMethod(field: field)
        #endif
        #if TESTING
        if ProcessInfo.processInfo.arguments.contains("--smoke") {smoke = Smoke(self)}
        #endif
        worker.boot(width: view.bounds.width, height: view.bounds.height-160) {self.receive($0, action: "boot", main: 0)}
    }
    override func viewDidLayoutSubviews() {
        super.viewDidLayoutSubviews()
        let top = navigationBar.frame.maxY
        table.frame = list.view.bounds
        if let store = store, store.state.depth == 2 {
            for (kind, control) in [(KINDS_FIELD,field as UIView),(KINDS_SAVE,save as UIView)] {
                let n = store.kind(kind)
                control.frame = CGRect(x:CGFloat(n.x),y:CGFloat(n.y)+top,width:CGFloat(n.width),height:CGFloat(n.height))
            }
        }
        status.frame = CGRect(x:20,y:view.bounds.height-100,width:view.bounds.width-40,height:65)
        view.bringSubviewToFront(status)
    }
    func post(_ kind: UInt32, target: UInt32 = 0, text: String = "", marked: Bool = false, main: Double = 0, action: String = "other") {
        worker.post(kind,target:target,text:text,marked:marked) {self.receive($0,action:action,main:main)}
    }
    func receive(_ raw: UnsafeMutableRawPointer, action: String, main: Double) {
        let start = CACurrentMediaTime()
        let previous = store?.state
        #if SCENE
        let next = Store(raw)
        precondition(previous == nil || next.state.base == previous!.revision, "scene base refused; restart")
        store = next
        #else
        if let store = store {store.apply(raw)} else {store = Store(raw)}
        #endif
        let store = store!
        if store.state.depth == 2 {
            let n = store.kind(KINDS_FIELD)
            field.accessibilityLabel = n.name
            field.isEnabled = n.focusable != 0
            // An older echo cannot replace live text while posted edits are still in flight.
            if !liveEditing && field.markedTextRange == nil {field.text = n.value}
            let s = store.kind(KINDS_SAVE)
            save.setTitle(s.name,for:.normal); save.accessibilityLabel = s.name
            save.isEnabled = s.focusable != 0
            detail.view.accessibilityElements = [field,save]
            #if TESTING
            if ProcessInfo.processInfo.arguments.contains("--seed-ax-order") {detail.view.accessibilityElements = [save,field]}
            #endif
            if previous?.depth != 2 {pushViewController(detail,animated:true)}
        } else {
            if viewControllers.count > 1 {setViewControllers([list],animated:false)}
            table.reloadData()
        }
        view.setNeedsLayout(); view.layoutIfNeeded()
        if action == "key" {
            turnsChecked += 1
            if store.kind(KINDS_FIELD).value != field.text {disagreement += 1}
        }
        let ms = main+(CACurrentMediaTime()-start)*1000
        if ["row","key","back"].contains(action) {samples[action,default:[]].append(ms)}
        if action == "back" {recordNavigation("applyBack")}
        updateStatus()
        #if TESTING
        smoke?.advance(action)
        #endif
    }
    func updateStatus() {
        guard let store = store else {return}
        let evidence: [String:Any] = ["url":store.state.url,"revision":store.state.revision,"focused":field.isFirstResponder,
            "marked":field.markedTextRange != nil,"engine":store.state.depth==2 ? store.kind(KINDS_FIELD).value : "",
            "checked":turnsChecked,"disagreement":disagreement,"began":gestureBegan,"cancelled":gestureCancelled,
            "completed":gestureCompleted,"scroll":scrollObserved,"retained":store.retained,"samples":samples,
            "navigation":navigationTrace,"owner":navigationOwner,"depth":viewControllers.count]
        let data = try! JSONSerialization.data(withJSONObject:evidence,options:[.sortedKeys])
        status.text = store.state.url
        status.accessibilityValue = String(decoding:data,as:UTF8.self)
    }
    func tableView(_ tableView: UITableView, numberOfRowsInSection section: Int) -> Int {store?.listRows.count ?? 0}
    func tableView(_ tableView: UITableView, heightForRowAt indexPath: IndexPath) -> CGFloat {CGFloat(store!.listRows[indexPath.row].height)}
    func tableView(_ tableView: UITableView, cellForRowAt indexPath: IndexPath) -> UITableViewCell {
        let cell = tableView.dequeueReusableCell(withIdentifier:"row") ?? UITableViewCell(style:.default,reuseIdentifier:"row")
        let row = store!.listRows[indexPath.row]
        cell.textLabel?.text = row.name
        cell.accessibilityLabel = row.name
        cell.accessibilityTraits = .button
        cell.accessibilityIdentifier = "row-\(row.order+1)"
        return cell
    }
    func tableView(_ tableView: UITableView, didSelectRowAt indexPath: IndexPath) {
        let start = CACurrentMediaTime()
        let target = store!.listRows[indexPath.row].target
        let work = (CACurrentMediaTime()-start)*1000
        post(EVENTS_ROW,target:target,main:work,action:"row")
    }
    func scrollViewDidScroll(_ scrollView: UIScrollView) {
        if scrollView.contentOffset.y > 100 {scrollObserved=true; updateStatus()}
    }
    func textFieldDidBeginEditing(_ textField: UITextField) {liveEditing=true;post(EVENTS_FOCUS)}
    func textFieldDidEndEditing(_ textField: UITextField) {liveEditing=false;post(EVENTS_BLUR)}
    @objc func changed() {
        let start = CACurrentMediaTime()
        #if TESTING
        if ProcessInfo.processInfo.arguments.contains("--seed-intermediate") {
            let n = store!.kind(KINDS_FIELD)
            post(EVENTS_TEXT,target:n.target,text:field.text ?? "",marked:field.markedTextRange != nil,action:"key")
            return
        }
        #endif
        if textScheduled {return}
        textScheduled = true
        let enqueue = (CACurrentMediaTime()-start)*1000
        // UIKit can notify during setMarkedText and again after unmarkText in one input turn.
        // Publish the settled platform observation once at the end of that main turn.
        DispatchQueue.main.async {
            let start = CACurrentMediaTime()
            self.textScheduled = false
            let n = self.store!.kind(KINDS_FIELD)
            let value = self.field.text ?? ""
            let marked = self.field.markedTextRange != nil
            self.post(EVENTS_TEXT,target:n.target,text:value,marked:marked,
                      main:enqueue+(CACurrentMediaTime()-start)*1000,action:"key")
        }
    }
    @objc func saved() {
        field.resignFirstResponder()
        post(EVENTS_SAVE,target:store!.kind(KINDS_SAVE).target)
    }
    func recordNavigation(_ callback: String) {
        navigationTrace.append(["callback":callback,"url":store?.state.url ?? "",
            "owner":navigationOwner,"depth":viewControllers.count,"progress":transitionCoordinator?.percentComplete ?? 0])
    }
    func navigationController(_ navigationController: UINavigationController, willShow viewController: UIViewController, animated: Bool) {
        if transitionCoordinator?.isInteractive == true {
            recordNavigation("willShowList")
        }
    }
    @objc func gesture(_ sender: UIGestureRecognizer) {
        if sender.state == .began {
            gestureBegan += 1
            navigationOwner = "platform"
            recordNavigation("gestureBegan")
            transitionCoordinator?.notifyWhenInteractionChanges {context in
                if context.isCancelled {self.gestureCancelled += 1} else {self.gestureCompleted += 1}
                self.recordNavigation(context.isCancelled ? "interactionCancelled" : "interactionCompleted")
                self.updateStatus()
            }
        } else if sender.state == .ended {recordNavigation("gestureEnded")}
        else if sender.state == .cancelled {recordNavigation("gestureCancelled")}
        updateStatus()
    }
    func navigationController(_ navigationController: UINavigationController, didShow viewController: UIViewController, animated: Bool) {
        if navigationOwner == "platform" {
            navigationOwner = "engine"
            recordNavigation(viewController === list ? "didShowList" : "didShowDetail")
        }
        if viewController === list && store?.state.depth == 2 {
            recordNavigation("postBack")
            let start = CACurrentMediaTime()
            post(EVENTS_BACK,main:(CACurrentMediaTime()-start)*1000,action:"back")
        }
        #if TESTING
        if viewController === detail && gestureCancelled > 0 && ProcessInfo.processInfo.arguments.contains("--seed-cancel-back") {
            recordNavigation("postBack")
            post(EVENTS_BACK,action:"back")
        }
        #endif
        updateStatus()
    }
}
