import QtQuick
import Quickshell
import Quickshell.Io
import qs.Commons
import qs.Commons as Commons
import qs.Ui

Panel {
  id: root
  moduleName: "semih.touchpad"
  manageIpc: false
  implicitWidth: trigger.implicitWidth
  implicitHeight: trigger.implicitHeight
  property var dataModel: ({})
  property bool failed: false
  property var queue: ({})
  property int cursor: -1
  readonly property var switches: ["running","smooth_scroll","zoom_enabled","palm_guard","edge_controls"]
  readonly property string helper: Quickshell.env("HOME") + "/.config/omarchy/plugins/semih.touchpad/control.py"
  Commons.Translations { id: tr; directory: Qt.resolvedUrl("i18n") }
  function request(key, value) {
    if (key) {
      queue[key] = Number(value)
      dataModel = Object.assign({},dataModel,{[key]:value})
    }
    if (job.running) return
    const keys = Object.keys(queue)
    const cmd = ["/usr/bin/python3",helper]
    if (keys.length) {
      const k = keys[0]
      cmd.push(k,String(queue[k]))
      delete queue[k]
    }
    job.command = cmd
    job.running = true
  }
  Process {
    id: job
    stdout: StdioCollector {
      onStreamFinished: {
        try {
          const d = JSON.parse(text)
          root.dataModel = Object.assign({},d,root.queue)
          root.failed = false
        } catch(e) { root.failed = true }
      }
    }
    onExited: function(code) {
      if (code !== 0) root.failed = true
      if (Object.keys(root.queue).length) Qt.callLater(function(){root.request()})
    }
  }
  Timer { interval: 1100; running: root.opened; repeat: true; onTriggered: root.request() }
  Component.onCompleted: request()
  onOpenedChanged: if (opened) {cursor=-1; request()}
  BarIconButton {
    id: trigger
    bar: root.bar
    anchors.fill: parent
    text: "\u{F07F8}"
    foreground: root.failed ? Commons.Color.urgent : root.barForeground
    opacity: root.dataModel.running ? 1 : 0.55
    onPressed: function(button) {root.toggle()}
  }
  readonly property color ink: bar ? bar.foreground : Commons.Color.foreground
  readonly property color tint: Commons.Color.accent
  readonly property color surface: Qt.alpha(ink,0.065)
  component Label: Text {
    textFormat: Text.PlainText
    font.family: "Adwaita Sans"
    font.pixelSize: Style.space(15)
    font.weight: Font.Medium
    color: root.ink
    elide: Text.ElideRight
    verticalAlignment: Text.AlignVCenter
  }
  component Glyph: Label {
    font.family: Style.font.family
    font.pixelSize: Style.space(18)
    horizontalAlignment: Text.AlignHCenter
    color: root.tint
  }
  component Switch: Rectangle {
    required property bool checked
    width: Style.space(37)
    height: Style.space(21)
    radius: height/2
    color: checked ? root.tint : Qt.alpha(root.ink,0.2)
    Behavior on color { ColorAnimation { duration: Style.duration(120) } }
    Rectangle {
      height: parent.height-Style.space(6)
      width: height
      x: parent.checked!==Commons.I18n.rightToLeft ? parent.width-width-Style.space(3) : Style.space(3)
      anchors.verticalCenter: parent.verticalCenter
      radius: width/2
      color: parent.checked ? Commons.Color.background : root.ink
      Behavior on x { NumberAnimation { duration: Style.duration(140); easing.type:Easing.OutCubic } }
    }
  }
  component Level: Item {
    id: level
    required property string name
    required property string glyph
    property bool edge: name==="edge_width_mm"
    enabled: root.dataModel[name] != null
    opacity: enabled ? 1 : 0.45
    property bool muted: name==="volume" && !!root.dataModel.muted
    height: Style.space(56)
    Glyph {
      id: symbol
      width: Style.space(30)
      anchors.verticalCenter: parent.verticalCenter
      text: level.muted ? "\u{F075F}" : level.glyph
      color: level.name==="brightness" ? "#e7b976" : root.tint
      MouseArea {
        anchors.fill: parent
        enabled: level.name==="volume"
        cursorShape: Qt.PointingHandCursor
        onClicked: root.request("muted",!level.muted)
      }
    }
    Item {
      anchors {left:symbol.right; leftMargin:Style.space(10); right:parent.right; verticalCenter:parent.verticalCenter}
      height: Style.space(44)
      Label {
        text: tr.t(level.muted?"muted":level.name)
        font.pixelSize: Style.space(14)
        anchors.left: parent.left
      }
      Label {
        text: Commons.I18n.formatNumber(Math.round(slider.liveValue))+(level.edge?" mm":"%")
        anchors.right: parent.right
        font.pixelSize: Style.space(14)
        font.weight: Font.DemiBold
        color: root.tint
      }
      PanelSlider {
        id: slider
        anchors.bottom: parent.bottom
        width: parent.width
        height: Style.space(24)
        bar: root.bar
        fillColor: symbol.color
        trackColor: Qt.alpha(root.ink,0.16)
        knobColor: root.ink
        trackHeight: Style.space(6)
        knobSize: Style.space(15)
        integer: true
        minimum: level.name==="brightness"?5:level.edge?3:0
        maximum: level.edge?12:100
        step: level.edge || level.name==="pointer_speed" ? 1 : 2
        value: Math.max(minimum,Math.min(maximum,Number(root.dataModel[level.name]||0)))
        onReleased: function(v){root.request(level.name,Math.round(v))}
        onRightClicked: if(level.name==="volume")root.request("muted",!level.muted)
      }
    }
  }
  KeyboardPanel {
    id: popup
    anchorItem: trigger
    owner: root
    bar: root.bar
    open: root.opened
    focusTarget: popup.loadedContent
    contentWidth: popup.fittedContentWidth(Style.space(356))
    contentHeight: popup.fittedContentHeight(popup.loadedContentHeight,Style.space(620))
    content: PanelKeyCatcher {
      anchors.fill: parent
      implicitHeight: body.implicitHeight
      onCloseRequested: root.close()
      onMoveRequested: function(dx,dy){root.cursor=Math.max(0,Math.min(4,root.cursor+dy))}
      onTabRequested: function(direction){root.cursor=(root.cursor+direction+5)%5}
      onActivateRequested: {
        const k=root.switches[root.cursor]
        if(k && (root.cursor===0 || root.dataModel.running)) root.request(k,!root.dataModel[k])
      }
      Column {
        id: body
        width: parent.width
        spacing: Style.space(12)
        Rectangle {
          width: parent.width
          height: Style.space(60)
          radius: Style.space(14)
          color: master.containsMouse || root.cursor===0 ? root.surface : "transparent"
          Rectangle {
            id: emblem
            anchors {left:parent.left; leftMargin:Style.space(5); verticalCenter:parent.verticalCenter}
            width: Style.space(46); height: width; radius: Style.space(15)
            color: Qt.alpha(root.tint,0.16)
            Glyph { anchors.centerIn:parent; text:trigger.text; font.pixelSize: Style.space(25) }
          }
          Column {
            anchors {left:emblem.right; leftMargin:Style.space(13); verticalCenter:parent.verticalCenter}
            spacing: Style.space(2)
            Label {text: tr.t("title"); font.pixelSize: Style.space(20); font.weight: Font.Bold}
            Label {
              text: tr.t(root.failed?"error":root.dataModel.running?"running":"off")
              color: root.failed?Commons.Color.urgent:Qt.alpha(root.ink,0.72)
              font.pixelSize: Style.space(13)
            }
          }
          Switch {
            checked: !!root.dataModel.running
            anchors {right:parent.right;rightMargin:Style.space(12);verticalCenter:parent.verticalCenter}
          }
          MouseArea {
            id: master
            anchors.fill: parent
            cursorShape: Qt.PointingHandCursor
            hoverEnabled: true
            onClicked: root.request("running",!root.dataModel.running)
          }
        }
        Rectangle {
          width: parent.width; height: Style.space(184)
          radius: Style.space(17); color: root.surface
          Column {
            anchors.centerIn: parent
            width: parent.width-Style.space(26)
            Level {
              width: parent.width
              name: "pointer_speed"
              glyph: "\u{F01C0}"
              enabled: !!root.dataModel.running
              opacity: enabled ? 1 : 0.45
            }
            Level {width:parent.width;name:"brightness";glyph:"\u{F00E0}"}
            Level {width:parent.width;name:"volume";glyph:"\u{F057E}"}
          }
        }
        Rectangle {
          width: parent.width
          height: rows.implicitHeight+Style.space(16)
          color: root.surface
          radius: Style.space(17)
          enabled: !!root.dataModel.running
          opacity: enabled?1:0.46
          Column {
            id: rows
            anchors.centerIn:parent
            width:parent.width-Style.space(14)
            Repeater {
              model: root.switches.slice(1)
              Rectangle {
                id: row
                required property int index
                required property string modelData
                property bool checked: !!root.dataModel[modelData]
                width: rows.width
                height: Style.space(index===3?62:46)
                radius: Style.space(11)
                color: hit.containsMouse || root.cursor===index+1 ? Qt.alpha(root.ink,0.09) : "transparent"
                Behavior on color {ColorAnimation {duration:Style.duration(110)}}
                Glyph {
                  id: mark
                  width: Style.space(30)
                  anchors {left:parent.left;leftMargin:Style.space(6);verticalCenter:parent.verticalCenter}
                  text: ["↕","\u{F0349}","\u{F0498}","\u{F07F8}"][row.index]
                  color: row.checked?root.tint:Qt.alpha(root.ink,0.65)
                }
                Column {
                  anchors {left:mark.right; leftMargin:Style.space(10);right:sw.left;rightMargin:Style.space(4);verticalCenter:parent.verticalCenter}
                  spacing:Style.space(2)
                  Label {text:tr.t(row.modelData);width:parent.width}
                  Label {visible:row.index===3;width:parent.width;text:tr.t("hint");font.pixelSize:Style.space(12);color:Qt.alpha(root.ink,0.72)}
                }
                Switch {
                  id: sw
                  anchors {right:parent.right;rightMargin:Style.space(6);verticalCenter:parent.verticalCenter}
                  checked:row.checked
                }
                MouseArea {
                  id:hit
                  anchors.fill:parent
                  hoverEnabled:true
                  cursorShape:Qt.PointingHandCursor
                  onClicked:root.request(row.modelData,!row.checked)
                }
              }
            }
            Level {
              anchors.horizontalCenter:parent.horizontalCenter
              width:parent.width-Style.space(12)
              name:"edge_width_mm";glyph:"↔"
              visible:!!root.dataModel.edge_controls
            }
          }
        }
      }
    }
  }
}
