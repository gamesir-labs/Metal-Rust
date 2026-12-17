import AppKit
import Metal
import QuartzCore

final class Reference: NSObject, NSApplicationDelegate {
    let device = MTLCreateSystemDefaultDevice()!
    var window: NSWindow!
    var layer: CAMetalLayer!
    var queue: MTLCommandQueue!
    var count = 0
    func applicationDidFinishLaunching(_ notification: Notification) {
        queue = device.makeCommandQueue()!
        window = NSWindow(contentRect: NSRect(x: 200, y: 200, width: 128, height: 128), styleMask: [.titled, .closable], backing: .buffered, defer: false)
        window.title = "Metal native presentation control"
        let view = NSView(frame: NSRect(x: 0, y: 0, width: 128, height: 128))
        layer = CAMetalLayer()
        layer.device = device
        layer.pixelFormat = .bgra8Unorm
        layer.frame = view.bounds
        layer.drawableSize = CGSize(width: 128, height: 128)
        view.layer = layer
        view.wantsLayer = true
        window.contentView = view
        window.makeKeyAndOrderFront(nil)
        NSApp.activate(ignoringOtherApps: true)
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.5) { self.draw() }
        DispatchQueue.main.asyncAfter(deadline: .now() + 10) { fputs("native presentation callback timed out\n", stderr); exit(1) }
    }
    func draw() {
        guard let drawable = layer.nextDrawable(), let command = queue.makeCommandBuffer() else { fputs("drawable unavailable\n", stderr); exit(1) }
        let desc = MTLRenderPassDescriptor()
        desc.colorAttachments[0].texture = drawable.texture
        desc.colorAttachments[0].loadAction = .clear
        desc.colorAttachments[0].storeAction = .store
        desc.colorAttachments[0].clearColor = MTLClearColor(red: 0.1, green: 0.6, blue: 0.3, alpha: 1.0)
        command.makeRenderCommandEncoder(descriptor: desc)!.endEncoding()
        drawable.addPresentedHandler { presented in
            if presented.presentedTime > 0 { print("native drawable presented at \(presented.presentedTime)"); exit(0) }
            DispatchQueue.main.asyncAfter(deadline: .now() + 0.1) { self.draw() }
        }
        command.present(drawable)
        command.commit()
        count += 1
    }
}
let app = NSApplication.shared
let delegate = Reference()
app.delegate = delegate
app.setActivationPolicy(.regular)
app.run()
