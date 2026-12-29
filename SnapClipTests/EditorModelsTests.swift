import AppKit
import CoreGraphics
import XCTest

@testable import SnapClip

@MainActor
final class EditorModelsTests: XCTestCase {
  private let styleStore = EditorToolStyleStore()

  private func makeState(
    size: CGSize = CGSize(width: 200, height: 200),
    scale: CGFloat = 2,
    tool: EditorTool = .selection
  ) -> EditorInteractionState {
    EditorInteractionState(
      sourcePixelSize: size,
      pointsToImageScale: scale,
      activeTool: tool
    )
  }

  private func metrics(_ scale: CGFloat = 2) -> EditorPointerMetrics {
    EditorPointerMetrics(modelPixelsPerPoint: scale)
  }

  private func snapshot(_ scale: CGFloat = 2) -> EditorStyleSnapshot {
    styleStore.styleSnapshot(scale: scale)
  }

  // MARK: Angles

  func testAngleNormalizationUsesHalfOpenRangeAndNormalizesNegative180() {
    XCTAssertEqual(EditorGeometry.normalizedAngle(180), 180)
    XCTAssertEqual(EditorGeometry.normalizedAngle(-180), 180)
    XCTAssertEqual(EditorGeometry.normalizedAngle(540), 180)
    XCTAssertEqual(EditorGeometry.normalizedAngle(-181), 179)
    XCTAssertEqual(EditorGeometry.normalizedAngle(181), -179)
  }

  func testShiftSnapUsesFifteenDegreeIncrements() {
    XCTAssertEqual(EditorGeometry.snappedAngle(7), 0)
    XCTAssertEqual(EditorGeometry.snappedAngle(8), 15)
    XCTAssertEqual(EditorGeometry.snappedAngle(373), 15)
  }

  // MARK: Geometry and crop state

  func testAspectFitRectKeepsAspectAndCenters() {
    let rect = EditorGeometry.aspectFitRect(
      for: CGSize(width: 200, height: 100),
      in: CGRect(x: 0, y: 0, width: 100, height: 100)
    )
    XCTAssertEqual(rect.width, 100, accuracy: 0.001)
    XCTAssertEqual(rect.height, 50, accuracy: 0.001)
    XCTAssertEqual(rect.midX, 50, accuracy: 0.001)
    XCTAssertEqual(rect.midY, 50, accuracy: 0.001)
  }

  func testCropSanitizationFloorsMinAndCeilsMaxWithinSource() {
    let crop = CropState(
      originalPixelBounds: CGRect(x: 0, y: 0, width: 100, height: 80),
      appliedCropRect: CGRect(x: 1.2, y: 2.7, width: 40.4, height: 30.1)
    )
    XCTAssertEqual(crop.appliedCropRect.minX, 1)
    XCTAssertEqual(crop.appliedCropRect.minY, 2)
    XCTAssertEqual(crop.appliedCropRect.maxX, 42, accuracy: 0.001)
    XCTAssertEqual(crop.appliedCropRect.maxY, 33, accuracy: 0.001)
  }

  // MARK: Style rendering

  func testStyleStoreRendersNominalValuesWithSessionScale() {
    let snapshot = styleStore.styleSnapshot(scale: 4)
    XCTAssertEqual(snapshot.stroke.nominalLineWidth, 4)
    XCTAssertEqual(snapshot.stroke.renderedLineWidthInPixels, 16)
    XCTAssertEqual(snapshot.text.nominalFontSize, 18)
    XCTAssertEqual(snapshot.text.renderedFontSizeInPixels, 72)
    XCTAssertEqual(snapshot.mosaic.nominalBrushWidth, 24)
    XCTAssertEqual(snapshot.mosaic.renderedBrushWidthInPixels, 96)
    XCTAssertEqual(snapshot.mosaic.renderedPixelScaleInPixels, 48)
    XCTAssertEqual(snapshot.mosaic.mode, .blackout)
  }

  func testMosaicModeIsCarriedIntoSnapshot() {
    styleStore.setMosaicMode(.pixelate)
    XCTAssertEqual(styleStore.styleSnapshot(scale: 2).mosaic.mode, .pixelate)
  }

  func testMosaicTipPreviewSizeMatchesPaintedSize() {
    // Retina in-place editor: 2 px per point, canvas shows 0.5 pt per px.
    let tip = MosaicBrushGeometry.displayTipSize(
      nominalBrushWidth: 24,
      pointsToImageScale: 2,
      viewPointsPerModelPixel: 0.5
    )
    XCTAssertEqual(tip, 24)

    let style = styleStore.styleSnapshot(scale: 2).mosaic
    let painted = MosaicBrushGeometry.coveredPath(
      points: [CGPoint(x: 100, y: 100)],
      width: style.renderedBrushWidthInPixels * 0.5,
      mode: .blackout
    ).boundingBoxOfPath
    XCTAssertEqual(painted.width, tip, accuracy: 0.001)
    XCTAssertEqual(painted.height, tip, accuracy: 0.001)
  }

  func testBlackoutStrokeCoversSquareEnds() {
    let path = MosaicBrushGeometry.coveredPath(
      points: [CGPoint(x: 0, y: 0), CGPoint(x: 100, y: 0)],
      width: 20,
      mode: .blackout
    )
    let box = path.boundingBoxOfPath
    XCTAssertEqual(box.minX, -10, accuracy: 0.001)
    XCTAssertEqual(box.maxX, 110, accuracy: 0.001)
    XCTAssertTrue(path.contains(CGPoint(x: -9, y: 9)))
    XCTAssertTrue(path.contains(CGPoint(x: 109, y: -9)))
  }

  func testStyleStoreKeepsOnlyNominalValuesAcrossSessions() {
    let snapshotLarge = styleStore.styleSnapshot(scale: 4)
    XCTAssertEqual(snapshotLarge.stroke.renderedLineWidthInPixels, 16)
    XCTAssertEqual(snapshotLarge.text.renderedFontSizeInPixels, 72)

    let snapshotSmall = styleStore.styleSnapshot(scale: 0.5)
    XCTAssertEqual(snapshotSmall.stroke.nominalLineWidth, 4)
    XCTAssertEqual(snapshotSmall.stroke.renderedLineWidthInPixels, 2)
    XCTAssertEqual(snapshotSmall.text.nominalFontSize, 18)
    XCTAssertEqual(snapshotSmall.text.renderedFontSizeInPixels, 9)
  }

  func testSessionStyleActionsUpdateCanvasDrawingDefaults() {
    let canvasStyleStore = EditorToolStyleStore()
    let canvas = EditorCanvasView(
      frame: CGRect(x: 0, y: 0, width: 200, height: 200),
      sourcePixelSize: CGSize(width: 200, height: 200),
      styleStore: canvasStyleStore,
      pointsToImageScale: 2
    )
    let core = EditorSessionCore(canvas: canvas)

    core.handleStyleAction(.strokeWidth(8))
    core.handleStyleAction(.strokeColor(.blue))

    let drawingStyle = canvas.styleStore.styleSnapshot(scale: 2).stroke
    XCTAssertEqual(drawingStyle.nominalLineWidth, 8)
    XCTAssertEqual(drawingStyle.renderedLineWidthInPixels, 16)
    XCTAssertEqual(drawingStyle.color, .blue)
  }

  // MARK: Shape creation

  func testRectangleCommitExpandsToMinimumDisplayExtent() {
    var state = makeState(tool: .rectangle)
    state.pointerDown(at: CGPoint(x: 100, y: 100), metrics: metrics(), styleSnapshot: snapshot())
    state.pointerDragged(to: CGPoint(x: 105, y: 105))
    state.pointerUp(at: CGPoint(x: 105, y: 105))

    XCTAssertEqual(state.annotations.count, 1)
    guard case .rectangle(let annotation)? = state.annotations.first else {
      return XCTFail("Expected rectangle")
    }
    XCTAssertEqual(annotation.rect.width, 12, accuracy: 0.001)
    XCTAssertEqual(annotation.rect.height, 12, accuracy: 0.001)
    XCTAssertEqual(state.contentRevision, 1)
    XCTAssertEqual(state.undoStack.count, 1)
  }

  func testDrawingOutsideAppliedCropCreatesNothing() {
    var state = makeState(tool: .rectangle)
    state.pointerDown(at: CGPoint(x: -10, y: 10), metrics: metrics(), styleSnapshot: snapshot())
    state.pointerDragged(to: CGPoint(x: 20, y: 20))
    state.pointerUp(at: CGPoint(x: 20, y: 20))
    XCTAssertTrue(state.annotations.isEmpty)
  }

  func testHorizontalAndVerticalLinesCanBeCommitted() {
    var state = makeState(tool: .line)
    state.pointerDown(at: CGPoint(x: 100, y: 100), metrics: metrics(), styleSnapshot: snapshot())
    state.pointerDragged(to: CGPoint(x: 100, y: 112))
    state.pointerUp(at: CGPoint(x: 100, y: 112))
    XCTAssertEqual(state.annotations.count, 1)
  }

  func testLineShorterThanMinimumIsDiscarded() {
    var state = makeState(tool: .line)
    state.pointerDown(at: CGPoint(x: 100, y: 100), metrics: metrics(), styleSnapshot: snapshot())
    state.pointerDragged(to: CGPoint(x: 100, y: 105))
    state.pointerUp(at: CGPoint(x: 100, y: 105))
    XCTAssertTrue(state.annotations.isEmpty)
    XCTAssertEqual(state.contentRevision, 0)
  }

  func testMosaicStrokeCreatesOneUndoRecord() {
    var state = makeState(tool: .mosaic)
    state.pointerDown(at: CGPoint(x: 10, y: 10), metrics: metrics(), styleSnapshot: snapshot())
    state.pointerDragged(to: CGPoint(x: 20, y: 20))
    state.pointerDragged(to: CGPoint(x: 30, y: 10))
    state.pointerUp(at: CGPoint(x: 30, y: 10))

    XCTAssertEqual(state.annotations.count, 1)
    guard case .mosaic(let annotation)? = state.annotations.first else {
      return XCTFail("Expected mosaic")
    }
    XCTAssertEqual(annotation.points.count, 3)
    XCTAssertEqual(state.contentRevision, 1)
    XCTAssertEqual(state.undoStack.count, 1)
  }

  // MARK: Brush and highlight

  private func drag(
    _ state: inout EditorInteractionState,
    from start: CGPoint,
    to end: CGPoint,
    keepsSquare: Bool = false
  ) {
    state.pointerDown(at: start, metrics: metrics(), styleSnapshot: snapshot())
    state.pointerDragged(to: end, keepsSquare: keepsSquare)
    state.pointerUp(at: end)
  }

  func testBrushStrokeCanBeMovedAndRecolored() {
    var state = makeState(tool: .brush)
    state.pointerDown(at: CGPoint(x: 10, y: 10), metrics: metrics(), styleSnapshot: snapshot())
    state.pointerDragged(to: CGPoint(x: 40, y: 20))
    state.pointerDragged(to: CGPoint(x: 70, y: 10))
    state.pointerUp(at: CGPoint(x: 70, y: 10))

    XCTAssertEqual(state.activeTool, .brush)
    XCTAssertNil(state.selectedObjectID)
    XCTAssertEqual(state.undoStack.count, 1)

    state.setActiveTool(.selection)
    drag(&state, from: CGPoint(x: 40, y: 20), to: CGPoint(x: 45, y: 40))
    XCTAssertTrue(state.updateSelectedShapeStroke(nominalLineWidth: 8, color: .blue))
    guard case .brush(let stroke)? = state.annotations.first else {
      return XCTFail("Expected brush")
    }
    XCTAssertEqual(
      stroke.points, [CGPoint(x: 15, y: 30), CGPoint(x: 45, y: 40), CGPoint(x: 75, y: 30)])
    XCTAssertEqual(stroke.style.color, .blue)
    XCTAssertEqual(stroke.style.nominalLineWidth, 8)
  }

  // MARK: Steps

  private func steps(in state: EditorInteractionState) -> [StepAnnotation] {
    state.annotations.compactMap {
      if case .step(let value) = $0 { return value }
      return nil
    }
  }

  private func numbers(_ state: EditorInteractionState) -> [Int] {
    steps(in: state).map(\.number)
  }

  private func click(_ state: inout EditorInteractionState, _ x: CGFloat, _ y: CGFloat) {
    let point = CGPoint(x: x, y: y)
    state.pointerDown(at: point, metrics: metrics(1), styleSnapshot: snapshot(1))
    state.pointerUp(at: point)
  }

  /// Steps at (50, 100), (100, 100) and so on, each 15 pixels in radius.
  private func makeSteps(_ count: Int) -> EditorInteractionState {
    var state = makeState(size: CGSize(width: 400, height: 300), scale: 1, tool: .step)
    for index in 1...count {
      click(&state, 50 * CGFloat(index), 100)
    }
    return state
  }

  private func type(_ digits: [Int], into index: Int, of state: inout EditorInteractionState) {
    state.beginStepNumberEdit(id: steps(in: state)[index].id)
    digits.forEach { state.typeStepDigit($0) }
    state.endStepNumberEdit(keep: true)
  }

  func testStepsCountOnAndCloseTheGap() {
    var state = makeSteps(3)
    XCTAssertEqual(numbers(state), [1, 2, 3])
    XCTAssertEqual(state.activeTool, .step)
    let ids = steps(in: state).map(\.id)

    // A click on a number selects it, even with the step tool.
    click(&state, 105, 100)
    XCTAssertEqual(numbers(state), [1, 2, 3])
    XCTAssertEqual(state.selectedObjectID, ids[1])

    state.deleteSelection()
    XCTAssertEqual(numbers(state), [1, 2])
    state.undo()
    XCTAssertEqual(numbers(state), [1, 2, 3])
    XCTAssertEqual(steps(in: state).map(\.id), ids)
    state.redo()
    click(&state, 300, 200)
    XCTAssertEqual(numbers(state), [1, 2, 3])
  }

  func testLaterStepsFollowATypedNumber() {
    var state = makeSteps(4)
    type([2, 0], into: 2, of: &state)
    XCTAssertEqual(numbers(state), [1, 2, 20, 21])
    XCTAssertEqual(state.nextStepNumber, 22)

    // The jump to 20 was made on purpose and stays.
    state.selectedObjectID = steps(in: state)[0].id
    state.deleteSelection()
    XCTAssertEqual(numbers(state), [1, 20, 21])
    state.undo()
    state.undo()
    XCTAssertEqual(numbers(state), [1, 2, 3, 4], "typing is one step")
    type([4], into: 0, of: &state)
    XCTAssertEqual(numbers(state), [4, 5, 6, 7])
  }

  func testTypingANumberCanBeCancelledAndNeverLeavesABlank() {
    var state = makeSteps(2)
    let undoCount = state.undoStack.count
    let first = steps(in: state)[0].id
    state.beginStepNumberEdit(id: first)
    for digit in [1, 2, 3, 4] { state.typeStepDigit(digit) }
    XCTAssertEqual(numbers(state), [123, 2])
    state.typeStepDigit(nil)
    XCTAssertEqual(numbers(state), [12, 2])
    state.endStepNumberEdit(keep: false)
    XCTAssertEqual(numbers(state), [1, 2])

    state.beginStepNumberEdit(id: first)
    state.typeStepDigit(nil)
    XCTAssertEqual(numbers(state), [0, 2])
    click(&state, 50, 100)
    XCTAssertEqual(numbers(state), [1, 2])
    XCTAssertEqual(state.undoStack.count, undoCount)
  }

  func testStepsWithArrowsStayInOnePiece() {
    var state = makeState(size: CGSize(width: 400, height: 300), scale: 1, tool: .step)
    func drag(from start: CGPoint, to end: CGPoint) {
      state.pointerDown(at: start, metrics: metrics(1), styleSnapshot: snapshot(1))
      state.pointerDragged(to: end)
      state.pointerUp(at: end)
    }
    drag(from: CGPoint(x: 2, y: 100), to: CGPoint(x: 100, y: 100))
    XCTAssertEqual(steps(in: state)[0].center, CGPoint(x: 15, y: 100), "whole circle inside")
    XCTAssertEqual(steps(in: state)[0].tip, CGPoint(x: 100, y: 100))

    drag(from: CGPoint(x: 15, y: 100), to: CGPoint(x: 900, y: 120))
    XCTAssertEqual(steps(in: state)[0].center, CGPoint(x: 315, y: 120), "stops at the edge")
    XCTAssertEqual(steps(in: state)[0].tip, CGPoint(x: 400, y: 120))

    XCTAssertTrue(state.updateSelectedShapeStroke(nominalLineWidth: 8))
    XCTAssertEqual(steps(in: state)[0].radius, 21)

    // A tiny drag is a click.
    drag(from: CGPoint(x: 200, y: 200), to: CGPoint(x: 206, y: 200))
    XCTAssertEqual(numbers(state), [1, 2])
    XCTAssertNil(steps(in: state)[1].tip)
  }

  func testRecroppingMovesStepsInOnePiece() {
    let step = StepAnnotation(
      id: UUID(), number: 20, center: CGPoint(x: 50, y: 60), tip: CGPoint(x: 90, y: 100),
      style: snapshot(1).stroke)
    let moved = CropAnnotationMath.offsetAnnotations(
      [.step(step)], offset: CGSize(width: -10, height: 5))
    guard case .step(let value)? = moved.first else { return XCTFail("Expected step") }
    XCTAssertEqual(value.center, CGPoint(x: 40, y: 65))
    XCTAssertEqual(value.tip, CGPoint(x: 80, y: 105))
    XCTAssertEqual(value.number, 20)
    // The numbering goes on after the crop, which starts a new state.
    let state = EditorInteractionState(
      sourcePixelSize: CGSize(width: 200, height: 200), annotations: moved)
    XCTAssertEqual(state.nextStepNumber, 21)
  }

  func testHighlightIsSelectedAfterDrawingAndSharesOneOpacity() {
    var state = makeState(tool: .highlight)
    drag(&state, from: CGPoint(x: 10, y: 10), to: CGPoint(x: 50, y: 40))
    var brighter = snapshot()
    brighter.highlight.opacity = 0.3
    state.pointerDown(at: CGPoint(x: 60, y: 60), metrics: metrics(), styleSnapshot: brighter)
    state.pointerDragged(to: CGPoint(x: 90, y: 90))
    state.pointerUp(at: CGPoint(x: 90, y: 90))

    XCTAssertEqual(state.highlights.count, 2)
    XCTAssertEqual(state.selectedObjectID, state.highlights.last?.id)
    XCTAssertEqual(state.highlights.map(\.style.opacity), [0.3, 0.3])
    state.undo()
    XCTAssertEqual(state.highlights.map(\.style.opacity), [0.75])
  }

  func testHighlightSliderDragIsOneUndoStep() {
    var state = makeState(tool: .highlight)
    drag(&state, from: CGPoint(x: 10, y: 10), to: CGPoint(x: 50, y: 40))
    for value in [0.6, 0.5, 0.4] {
      state.previewHighlightOpacity(value)
    }
    state.commitHighlightOpacity()
    XCTAssertEqual(state.highlights.first?.style.opacity, 0.4)
    XCTAssertEqual(state.undoStack.count, 2)

    XCTAssertTrue(state.updateSelectedHighlightShape(.ellipse))
    XCTAssertEqual(state.highlights.first?.style.shape, .ellipse)
    state.undo()
    state.undo()
    XCTAssertEqual(state.highlights.first?.style.opacity, 0.75)
    XCTAssertEqual(state.highlights.first?.style.shape, .roundedRectangle)
  }

  func testShiftKeepsHighlightSquareInsideTheImage() {
    var state = makeState(tool: .highlight)
    drag(&state, from: CGPoint(x: 20, y: 30), to: CGPoint(x: 60, y: 45), keepsSquare: true)
    XCTAssertEqual(state.highlights.first?.rect, CGRect(x: 20, y: 30, width: 40, height: 40))

    state.setActiveTool(.highlight)
    drag(&state, from: CGPoint(x: 20, y: 30), to: CGPoint(x: 90, y: 0), keepsSquare: true)
    XCTAssertEqual(state.highlights.last?.rect, CGRect(x: 20, y: 0, width: 30, height: 30))
  }

  func testAnnotationsInsideAHighlightAreHitFirst() {
    var state = makeState(tool: .rectangle)
    drag(&state, from: CGPoint(x: 30, y: 30), to: CGPoint(x: 50, y: 50))
    let rectangle = state.annotations[0].id
    state.setActiveTool(.highlight)
    drag(&state, from: CGPoint(x: 10, y: 10), to: CGPoint(x: 90, y: 90))
    let highlight = state.annotations[1].id

    XCTAssertEqual(state.hitTest(at: CGPoint(x: 40, y: 40), metrics: metrics())?.id, rectangle)
    XCTAssertEqual(state.hitTest(at: CGPoint(x: 75, y: 75), metrics: metrics())?.id, highlight)
  }

  // MARK: Selection and undo

  func testDeleteSelectionAndUndoRestoreAnnotation() {
    var state = makeState()
    let style = snapshot().stroke
    let id = UUID()
    let annotation = ShapeAnnotation(
      id: id,
      rect: CGRect(x: 10, y: 10, width: 50, height: 50),
      style: style
    )
    state.annotations = [.rectangle(annotation)]
    state.selectedObjectID = id

    state.deleteSelection()
    XCTAssertTrue(state.annotations.isEmpty)
    XCTAssertEqual(state.contentRevision, 1)

    state.undo()
    XCTAssertEqual(state.annotations.count, 1)
    XCTAssertEqual(state.annotations.first?.id, id)
    XCTAssertEqual(state.contentRevision, 2)
  }

  private func drawRectangle(_ state: inout EditorInteractionState, at origin: CGFloat) {
    state.pointerDown(
      at: CGPoint(x: origin, y: origin), metrics: metrics(), styleSnapshot: snapshot())
    state.pointerDragged(to: CGPoint(x: origin + 40, y: origin + 40))
    state.pointerUp(at: CGPoint(x: origin + 40, y: origin + 40))
  }

  func testUndoThenRedoStepsThroughAnnotations() {
    var state = makeState(tool: .rectangle)
    drawRectangle(&state, at: 10)
    drawRectangle(&state, at: 100)
    let drawn = state.annotations
    XCTAssertEqual(drawn.count, 2)
    XCTAssertFalse(state.canRedo)

    state.undo()
    state.undo()
    XCTAssertTrue(state.annotations.isEmpty)
    XCTAssertFalse(state.canUndo)

    state.redo()
    XCTAssertEqual(state.annotations, Array(drawn.prefix(1)))
    state.redo()
    XCTAssertEqual(state.annotations, drawn)
    XCTAssertFalse(state.canRedo)

    state.undo()
    XCTAssertEqual(state.annotations.count, 1)
  }

  func testNewEditClearsRedo() {
    var state = makeState(tool: .rectangle)
    drawRectangle(&state, at: 10)
    state.undo()
    XCTAssertTrue(state.canRedo)
    drawRectangle(&state, at: 100)
    XCTAssertFalse(state.canRedo)
    let annotations = state.annotations
    state.redo()
    XCTAssertEqual(state.annotations, annotations)
  }

  func testUndoAndRedoRestoreStrokeStyle() {
    var state = makeState(tool: .rectangle)
    drawRectangle(&state, at: 10)
    let original = state.annotations
    XCTAssertTrue(state.updateSelectedShapeStroke(nominalLineWidth: 8))
    let changed = state.annotations

    state.undo()
    XCTAssertEqual(state.annotations, original)
    state.redo()
    XCTAssertEqual(state.annotations, changed)
  }

  func testUndoShortcutMatching() {
    func match(
      _ characters: String?, _ keyCode: UInt16, _ modifiers: NSEvent.ModifierFlags
    ) -> EditorUndoShortcut? {
      EditorUndoShortcut(characters: characters, keyCode: keyCode, modifiers: modifiers)
    }
    XCTAssertEqual(match("z", 6, .command), .undo)
    XCTAssertEqual(match("z", 6, [.command, .capsLock]), .undo)
    XCTAssertEqual(match("y", 16, .command), .redo)
    XCTAssertEqual(match("Z", 6, [.command, .shift]), .redo)
    XCTAssertEqual(match("я", 6, .command), .undo)
    XCTAssertNil(match("z", 6, []))
    XCTAssertNil(match("z", 6, [.command, .option]))
    XCTAssertNil(match("c", 8, .command))
  }

  func testArrowHeadHasTheSameSizeAtEveryScale() {
    func head(_ width: CGFloat, scale: CGFloat) -> CGFloat {
      EditorGeometry.arrowHeadLength(
        for: EditorStrokeStyle(
          nominalLineWidth: width, renderedLineWidthInPixels: width * scale, color: .coral))
    }
    XCTAssertEqual(head(2, scale: 1), 20)
    XCTAssertEqual(head(2, scale: 2), 40)
    XCTAssertEqual(head(4, scale: 2), 56)
  }

  /// A canvas of 400 x 300 points in a window, showing as many pixels.
  private func makeCanvasInWindow() -> (EditorCanvasView, NSWindow) {
    let size = CGSize(width: 400, height: 300)
    let canvas = EditorCanvasView(
      frame: CGRect(origin: .zero, size: size), sourcePixelSize: size,
      styleStore: EditorToolStyleStore())
    canvas.viewportEdgeInsets = NSEdgeInsets()
    let window = NSWindow(
      contentRect: canvas.frame, styleMask: [.borderless], backing: .buffered, defer: false)
    window.isReleasedWhenClosed = false
    window.contentView = canvas
    canvas.setInteractionState(
      EditorInteractionState(sourcePixelSize: size, pointsToImageScale: 1))
    canvas.layoutSubtreeIfNeeded()
    return (canvas, window)
  }

  private func mouse(
    _ type: NSEvent.EventType, _ point: CGPoint, in window: NSWindow, clicks: Int = 1
  ) throws -> NSEvent {
    try XCTUnwrap(
      NSEvent.mouseEvent(
        with: type, location: CGPoint(x: point.x, y: 300 - point.y), modifierFlags: [],
        timestamp: 0, windowNumber: window.windowNumber, context: nil, eventNumber: 0,
        clickCount: clicks, pressure: 1))
  }

  private func texts(_ canvas: EditorCanvasView) -> [TextAnnotation] {
    canvas.interactionState.annotations.compactMap {
      if case .text(let value) = $0 { return value }
      return nil
    }
  }

  func testEditingAnExistingText() throws {
    let (canvas, window) = makeCanvasInWindow()
    defer { window.close() }
    let style = EditorTextStyle(
      fontDesign: .monospaced, nominalFontSize: 30, renderedFontSizeInPixels: 30,
      rotationDegrees: 0, color: .blue)
    var state = canvas.snapshotInteractionState()
    state.commitNewText(
      text: "first", frame: CGRect(x: 50, y: 50, width: 120, height: 40), style: style)
    canvas.setInteractionState(state)
    let id = try XCTUnwrap(texts(canvas).first?.id)

    func edit(_ text: String) throws {
      canvas.mouseDown(
        with: try mouse(.leftMouseDown, CGPoint(x: 100, y: 70), in: window, clicks: 2))
      let field = try XCTUnwrap(canvas.subviews.compactMap { $0 as? NSTextView }.first)
      field.string = text
      canvas.commitPendingInlineText()
    }

    // The toolbar is still set to another font and color.
    try edit("second")
    XCTAssertEqual(texts(canvas).map(\.text), ["second"])
    XCTAssertEqual(texts(canvas).first?.style, style)

    // Emptying it deletes it, and undo brings it back.
    try edit("")
    XCTAssertTrue(texts(canvas).isEmpty)
    XCTAssertFalse(canvas.isInlineTextEditing)
    canvas.undo()
    XCTAssertEqual(texts(canvas).map(\.id), [id])

    // The next text is a new one.
    canvas.setActiveTool(.text)
    canvas.mouseDown(with: try mouse(.leftMouseDown, CGPoint(x: 200, y: 200), in: window))
    try XCTUnwrap(canvas.subviews.compactMap { $0 as? NSTextView }.first).string = "third"
    canvas.commitPendingInlineText()
    XCTAssertEqual(texts(canvas).map(\.text), ["second", "third"])
  }

  func testLeftHandleChangesTheWidthOfAText() throws {
    let (canvas, window) = makeCanvasInWindow()
    defer { window.close() }
    var state = canvas.snapshotInteractionState()
    state.commitNewText(
      text: "some words", frame: CGRect(x: 100, y: 100, width: 200, height: 60),
      style: EditorTextStyle(
        fontDesign: .system, nominalFontSize: 18, renderedFontSizeInPixels: 18,
        rotationDegrees: 0, color: .coral))
    canvas.setInteractionState(state)

    canvas.mouseDown(with: try mouse(.leftMouseDown, CGPoint(x: 100, y: 130), in: window))
    canvas.mouseDragged(with: try mouse(.leftMouseDragged, CGPoint(x: 140, y: 130), in: window))
    canvas.mouseUp(with: try mouse(.leftMouseUp, CGPoint(x: 140, y: 130), in: window))

    let frame = try XCTUnwrap(texts(canvas).first).frame
    XCTAssertEqual(frame.minX, 140, accuracy: 0.5)
    XCTAssertEqual(frame.maxX, 300, accuracy: 0.5)
  }

  func testUndoShortcutEventsDriveTheEditorSession() throws {
    let canvas = EditorCanvasView(
      frame: CGRect(x: 0, y: 0, width: 200, height: 200),
      sourcePixelSize: CGSize(width: 200, height: 200),
      styleStore: EditorToolStyleStore()
    )
    let core = EditorSessionCore(canvas: canvas)
    let bitmap = try XCTUnwrap(
      NSBitmapImageRep(
        bitmapDataPlanes: nil, pixelsWide: 200, pixelsHigh: 200,
        bitsPerSample: 8, samplesPerPixel: 4, hasAlpha: true, isPlanar: false,
        colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0))
    try core.begin(
      pngData: XCTUnwrap(bitmap.representation(using: .png, properties: [:])),
      pixelSize: CGSize(width: 200, height: 200),
      capturedAt: Date(),
      target: .newCapture(capturedAt: Date()),
      sourceRevision: 0,
      pointsToImageScale: 1
    )
    var state = canvas.snapshotInteractionState()
    state.setActiveTool(.rectangle)
    drawRectangle(&state, at: 10)
    canvas.setInteractionState(state)

    func press(_ key: String, _ keyCode: UInt16) throws -> Bool {
      core.handleUndoShortcut(
        try XCTUnwrap(
          NSEvent.keyEvent(
            with: .keyDown, location: .zero, modifierFlags: .command,
            timestamp: 0, windowNumber: 0, context: nil, characters: key,
            charactersIgnoringModifiers: key, isARepeat: false, keyCode: keyCode)))
    }
    XCTAssertTrue(try press("z", 6))
    XCTAssertTrue(canvas.snapshotInteractionState().annotations.isEmpty)
    XCTAssertTrue(try press("y", 16))
    XCTAssertEqual(canvas.snapshotInteractionState().annotations.count, 1)
    XCTAssertFalse(try press("c", 8))
  }

  func testSelectedShapeStyleChangeProducesOneUndoPerAction() {
    var state = makeState()
    let id = UUID()
    let annotation = ShapeAnnotation(
      id: id,
      rect: CGRect(x: 10, y: 10, width: 50, height: 50),
      style: snapshot().stroke
    )
    state.annotations = [.rectangle(annotation)]
    state.selectedObjectID = id

    XCTAssertTrue(
      state.updateSelectedShapeStroke(
        nominalLineWidth: 8,
        color: .blue
      )
    )
    XCTAssertEqual(state.contentRevision, 1)
    XCTAssertEqual(state.undoStack.count, 1)

    XCTAssertTrue(state.updateSelectedShapeStroke(nominalLineWidth: 2))
    XCTAssertEqual(state.contentRevision, 2)
    XCTAssertEqual(state.undoStack.count, 2)

    guard case .rectangle(let updated)? = state.annotations.first else {
      return XCTFail("Expected rectangle")
    }
    XCTAssertEqual(updated.style.nominalLineWidth, 2)
    XCTAssertEqual(updated.style.renderedLineWidthInPixels, 4)
  }

  func testTextRotationGestureMergesIntoOneUndoRecord() {
    var state = makeState()
    let id = UUID()
    let annotation = TextAnnotation(
      id: id,
      text: "hello",
      frame: CGRect(x: 10, y: 10, width: 80, height: 24),
      style: EditorTextStyle(
        fontDesign: .system,
        nominalFontSize: 18,
        renderedFontSizeInPixels: 36,
        rotationDegrees: 0,
        color: .coral
      )
    )
    state.annotations = [.text(annotation)]
    state.selectedObjectID = id

    XCTAssertTrue(state.beginSelectedTextRotation())
    XCTAssertTrue(state.setSelectedTextRotation(22))
    XCTAssertTrue(state.setSelectedTextRotation(30, snapping: true))
    state.endSelectedTextRotation()

    XCTAssertEqual(state.contentRevision, 1)
    XCTAssertEqual(state.undoStack.count, 1)

    state.undo()
    guard case .text(let restored)? = state.annotations.first else {
      return XCTFail("Expected text")
    }
    XCTAssertEqual(restored.style.rotationDegrees, 0)
  }

  func testTextRotationCancellationRestoresOriginalAngleWithoutUndo() {
    var state = makeState()
    let id = UUID()
    let annotation = TextAnnotation(
      id: id,
      text: "hello",
      frame: CGRect(x: 10, y: 10, width: 80, height: 24),
      style: EditorTextStyle(
        fontDesign: .system,
        nominalFontSize: 18,
        renderedFontSizeInPixels: 36,
        rotationDegrees: 45,
        color: .coral
      )
    )
    state.annotations = [.text(annotation)]
    state.selectedObjectID = id

    state.beginSelectedTextRotation()
    state.setSelectedTextRotation(120)
    state.cancelSelectedTextRotation()
    guard case .text(let restored)? = state.annotations.first else {
      return XCTFail("Expected text")
    }
    XCTAssertEqual(restored.style.rotationDegrees, 45)
    XCTAssertTrue(state.undoStack.isEmpty)
    XCTAssertEqual(state.contentRevision, 0)
  }

  func testHitTestFindsRotatedTextInRotatedFrame() {
    let style = EditorTextStyle(
      fontDesign: .system,
      nominalFontSize: 18,
      renderedFontSizeInPixels: 36,
      rotationDegrees: 90,
      color: .coral
    )
    let annotation = TextAnnotation(
      id: UUID(),
      text: "hello",
      frame: CGRect(x: 100, y: 100, width: 100, height: 50),
      style: style
    )
    var state = makeState()
    state.annotations = [.text(annotation)]

    XCTAssertNotNil(state.hitTest(at: CGPoint(x: 150, y: 85), metrics: metrics()))
    XCTAssertNil(state.hitTest(at: CGPoint(x: 200, y: 100), metrics: metrics()))
  }

  // MARK: Crop reducer

  func testCropApplyChangesRevisionAndUndoRestoresAppliedRect() {
    var state = makeState()
    state.enterCropMode()
    state.resizeCropDraft(.bottomRight, to: CGPoint(x: 150, y: 150))
    state.applyCropDraft()

    XCTAssertEqual(state.crop.appliedCropRect.width, 150)
    XCTAssertEqual(state.contentRevision, 1)
    XCTAssertEqual(state.undoStack.count, 1)

    state.undo()
    XCTAssertEqual(state.crop.appliedCropRect.width, 200)
    XCTAssertEqual(state.crop.appliedCropRect.height, 200)
    XCTAssertEqual(state.contentRevision, 2)
  }

  func testCropNoChangeApplyDoesNotCreateUndoOrRevision() {
    var state = makeState()
    state.enterCropMode()
    state.applyCropDraft()
    XCTAssertNil(state.crop.draftCropRect)
    XCTAssertEqual(state.contentRevision, 0)
    XCTAssertTrue(state.undoStack.isEmpty)
  }

  func testFirstUndoWhileCropDraftActiveDiscardsDraftOnly() {
    var state = makeState()
    state.enterCropMode()
    state.resizeCropDraft(.bottomRight, to: CGPoint(x: 80, y: 80))
    XCTAssertNotNil(state.crop.draftCropRect)

    state.undo()
    XCTAssertNil(state.crop.draftCropRect)
    XCTAssertEqual(state.crop.appliedCropRect.width, 200)
    XCTAssertEqual(state.contentRevision, 0)
    XCTAssertTrue(state.undoStack.isEmpty)
  }

  func testCropDraftStaysWithinSourceAndMinimumSize() {
    var state = makeState(size: CGSize(width: 100, height: 100))
    state.enterCropMode()
    state.resizeCropDraft(.bottomRight, to: CGPoint(x: 10, y: 10))
    guard let draft = state.crop.draftCropRect else {
      return XCTFail("Expected crop draft")
    }
    XCTAssertGreaterThanOrEqual(draft.width, 32)
    XCTAssertGreaterThanOrEqual(draft.height, 32)

    state.resizeCropDraft(.bottomRight, to: CGPoint(x: 500, y: 500))
    XCTAssertEqual(state.crop.draftCropRect?.maxX, 100)
    XCTAssertEqual(state.crop.draftCropRect?.maxY, 100)
  }
}
