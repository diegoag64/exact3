import UIKit

@main
final class CollectionApp: UIResponder, UIApplicationDelegate, UICollectionViewDataSource,
  UICollectionViewDelegateFlowLayout
{
  var window: UIWindow?

  func application(
    _ application: UIApplication,
    didFinishLaunchingWithOptions options: [UIApplication
      .LaunchOptionsKey: Any]? = nil
  ) -> Bool {
    let window = UIWindow(frame: UIScreen.main.bounds)
    let controller = UIViewController()
    installCollection(in: controller.view, frame: window.bounds)
    window.rootViewController = controller
    window.makeKeyAndVisible()
    self.window = window
    return true
  }

  private func installCollection(in view: UIView, frame: CGRect) {
    let flow = UICollectionViewFlowLayout()
    flow.minimumInteritemSpacing = 0
    flow.minimumLineSpacing = 0
    flow.sectionInset.top = 80
    let list = UICollectionView(frame: frame, collectionViewLayout: flow)
    list.contentInsetAdjustmentBehavior = .never
    list.autoresizingMask = [.flexibleWidth, .flexibleHeight]
    list.register(UICollectionViewCell.self, forCellWithReuseIdentifier: "tile")
    list.dataSource = self
    list.delegate = self
    view.addSubview(list)
  }

  func collectionView(
    _ collectionView: UICollectionView, layout: UICollectionViewLayout,
    sizeForItemAt indexPath: IndexPath
  ) -> CGSize {
    let left = floor(collectionView.bounds.width * 0.52)
    return CGSize(
      width: indexPath.item % 2 == 0 ? left : collectionView.bounds.width - left, height: 320)
  }

  func collectionView(_ collectionView: UICollectionView, numberOfItemsInSection section: Int)
    -> Int
  {
    160
  }

  func collectionView(_ collectionView: UICollectionView, cellForItemAt indexPath: IndexPath)
    -> UICollectionViewCell
  {
    let cell = collectionView.dequeueReusableCell(withReuseIdentifier: "tile", for: indexPath)
    let name = "\(indexPath.item / 2)-\(indexPath.item % 2)"
    var content = UIListContentConfiguration.cell()
    content.text = "Tile \(name)"
    cell.contentConfiguration = content
    cell.isAccessibilityElement = true
    cell.accessibilityTraits = .button
    cell.accessibilityLabel = "Tile \(name)"
    cell.accessibilityIdentifier = "tile-\(name)"
    return cell
  }

  func collectionView(_ collectionView: UICollectionView, didSelectItemAt indexPath: IndexPath) {
    let detail = UILabel(frame: collectionView.bounds)
    detail.frame.origin = .zero
    detail.accessibilityIdentifier = "detail"
    detail.text = "Tile \(indexPath.item / 2)-\(indexPath.item % 2)"
    detail.textAlignment = .center
    detail.backgroundColor = .systemBackground
    collectionView.superview?.addSubview(detail)
    collectionView.removeFromSuperview()
  }
}
