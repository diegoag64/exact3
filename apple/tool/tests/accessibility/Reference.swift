import UIKit
// The product screen of apps/product-tabs built by hand with UIKit, as an app following
// Apple's guidelines exposes it: a tab bar container with the tabBar trait holding buttons
// that are selected while chosen; named groups as semantic groups; a toggle button that is
// selected while on; UIKit's own progress view and activity indicator; a link with the link
// trait; a promo whose subtree leaves the tree when hidden; a named modal dialog that posts
// screenChanged as it opens and closes. Frames are the fixture's fixed sizes.
final class ReferenceScreen: UIView {
    var tab = "details", filter = "all", sorted = false, uploaded = false, promo = true, confirming = false
    var announcements: [[String: Any]] = []
    let tabBar = UIView(), tabs = ["Details", "Reviews", "Stock"].map { ReferenceScreen.button($0) }
    let summary = UILabel()
    let filters = UIView(), radios = ["All", "Open"].map { ReferenceScreen.button($0) }
    let options = UIView(), sort = ReferenceScreen.button("Sort by price"), reload = ReferenceScreen.button("Reload")
    let hide = ReferenceScreen.button("Hide promo")
    let spinner = UIActivityIndicatorView(style: .medium), bar = UIProgressView(progressViewStyle: .default)
    let more = ReferenceScreen.button("Upload more"), link = ReferenceScreen.button("Return policy")
    let promoView = UIView(), promoLines = [UILabel(), UILabel()]
    let delete = ReferenceScreen.button("Delete item")
    let dialog = UIView(), warning = UILabel(), cancel = ReferenceScreen.button("Cancel"), confirm = ReferenceScreen.button("Delete")

    static func button(_ title: String) -> UIButton {
        let b = UIButton(type: .system); b.setTitle(title, for: .normal); return b
    }
    override init(frame: CGRect) {
        super.init(frame: frame)
        backgroundColor = .systemBackground
        func place(_ view: UIView, in parent: UIView, _ x: CGFloat, _ y: CGFloat, _ w: CGFloat, _ h: CGFloat) {
            view.frame = CGRect(x: x, y: y, width: w, height: h); parent.addSubview(view)
        }
        place(tabBar, in: self, 0, 0, 360, 44)
        tabBar.accessibilityTraits = .tabBar; tabBar.accessibilityLabel = "Sections"
        for (i, b) in tabs.enumerated() { place(b, in: tabBar, CGFloat(i) * 120, 0, 120, 44) }
        place(summary, in: self, 0, 44, 360, 44)
        place(filters, in: self, 0, 88, 360, 44)
        filters.accessibilityContainerType = .semanticGroup; filters.accessibilityLabel = "Filter"
        for (i, b) in radios.enumerated() { place(b, in: filters, CGFloat(i) * 180, 0, 180, 44) }
        place(options, in: self, 0, 132, 360, 44)
        options.accessibilityContainerType = .semanticGroup; options.accessibilityLabel = "Options"
        sort.changesSelectionAsPrimaryAction = true
        place(sort, in: options, 0, 0, 180, 44); place(reload, in: options, 180, 0, 180, 44)
        place(hide, in: self, 0, 176, 360, 40)
        place(spinner, in: self, 0, 216, 44, 44); spinner.accessibilityLabel = "Loading reviews"; spinner.startAnimating()
        place(bar, in: self, 44, 216, 316, 44); bar.accessibilityLabel = "Upload"
        place(more, in: self, 0, 260, 360, 44)
        place(link, in: self, 0, 304, 360, 44); link.accessibilityTraits = .link
        place(promoView, in: self, 0, 348, 360, 88)
        promoLines[0].text = "Free shipping this week"; promoLines[1].text = "On orders over 50"
        place(promoLines[0], in: promoView, 0, 0, 360, 44); place(promoLines[1], in: promoView, 0, 44, 360, 44)
        place(delete, in: self, 0, 436, 360, 44)
        dialog.frame = CGRect(x: 0, y: 480, width: 360, height: 132)
        dialog.accessibilityViewIsModal = true; dialog.accessibilityContainerType = .semanticGroup; dialog.accessibilityLabel = "Delete item?"
        warning.text = "This cannot be undone."
        place(warning, in: dialog, 0, 0, 360, 44); place(cancel, in: dialog, 0, 44, 360, 44); place(confirm, in: dialog, 0, 88, 360, 44)
        render()
    }
    required init?(coder: NSCoder) { fatalError("built in code") }

    /// What a press on the control named `name` does to the hand-built screen's state.
    func press(_ name: String) {
        switch name {
        case "Details", "Reviews", "Stock": tab = name.lowercased()
        case "All", "Open": filter = name.lowercased()
        case "Sort by price": sorted.toggle()
        case "Upload more": uploaded.toggle()
        case "Hide promo": promo.toggle()
        case "Delete item": confirming = true
        case "Cancel", "Delete": confirming = false
        default: break
        }
        render()
    }
    func render() {
        for b in tabs { b.isSelected = b.currentTitle?.lowercased() == tab }
        summary.text = tab == "details" ? "A waxed canvas tote." : tab == "reviews" ? "4.8 from 210 reviews." : "12 in stock."
        for b in radios { b.isSelected = b.currentTitle?.lowercased() == filter }
        sort.isSelected = sorted
        bar.setProgress(uploaded ? 0.8 : 0.4, animated: false)
        promoView.accessibilityElementsHidden = !promo
        if confirming != (dialog.superview != nil) {
            if confirming { addSubview(dialog) } else { dialog.removeFromSuperview() }
            UIAccessibility.post(notification: .screenChanged, argument: confirming ? dialog : nil)
            announcements.append(["notification": "screenChanged", "label": confirming ? dialog.accessibilityLabel ?? "" : ""])
        }
    }
}
