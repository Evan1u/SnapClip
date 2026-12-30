import Foundation

/// Words that stand alone on buttons and in tables. Without a sentence around
/// them the system guesses wrong: a switch that is “On” became “在…上”.
enum TranslationGlossary {
  static func translation(of text: String, to direction: TranslationDirection) -> String? {
    let word = text.trimmingCharacters(in: .whitespacesAndNewlines)
    return switch direction {
    case .toChinese: chinese[word.lowercased()]
    case .toEnglish: english[word]
    }
  }

  private static let chinese = [
    "on": "开", "off": "关", "yes": "是", "no": "否", "ok": "好", "none": "无", "all": "全部",
    "open": "打开", "close": "关闭", "save": "保存", "cancel": "取消", "done": "完成",
    "apply": "应用", "back": "返回", "next": "下一步", "skip": "跳过", "retry": "重试",
    "edit": "编辑", "view": "查看", "copy": "复制", "cut": "剪切", "paste": "粘贴",
    "undo": "撤销", "redo": "重做", "delete": "删除", "remove": "移除", "add": "添加",
    "new": "新建", "search": "搜索", "find": "查找", "share": "共享", "print": "打印",
    "file": "文件", "window": "窗口", "help": "帮助", "about": "关于", "home": "首页",
    "settings": "设置", "preferences": "偏好设置", "general": "通用", "advanced": "高级",
    "status": "状态", "state": "状态", "type": "类型", "name": "名称", "size": "大小",
    "date": "日期", "time": "时间", "total": "合计", "amount": "金额", "price": "价格",
    "quantity": "数量", "notes": "备注", "region": "地区", "owner": "负责人",
    "active": "已启用", "enabled": "已启用", "disabled": "已停用", "pending": "待处理",
    "north": "北部", "south": "南部", "east": "东部", "west": "西部",
    "sign in": "登录", "log in": "登录", "sign out": "退出登录", "log out": "退出登录",
    "sign up": "注册", "learn more": "了解更多",
  ]

  private static let english = [
    "开": "On", "关": "Off", "是": "Yes", "否": "No", "好": "OK", "好的": "OK", "无": "None",
    "全部": "All", "打开": "Open", "关闭": "Close", "保存": "Save", "取消": "Cancel",
    "确定": "OK", "确认": "Confirm", "完成": "Done", "已完成": "Done", "应用": "Apply",
    "返回": "Back", "下一步": "Next", "上一步": "Back", "跳过": "Skip", "重试": "Retry",
    "编辑": "Edit", "查看": "View", "复制": "Copy", "剪切": "Cut", "粘贴": "Paste",
    "撤销": "Undo", "重做": "Redo", "删除": "Delete", "移除": "Remove", "添加": "Add",
    "新建": "New", "搜索": "Search", "查找": "Find", "分享": "Share", "共享": "Share",
    "打印": "Print", "文件": "File", "窗口": "Window", "帮助": "Help", "关于": "About",
    "首页": "Home", "设置": "Settings", "通用": "General", "高级": "Advanced",
    "状态": "Status", "类型": "Type", "名称": "Name", "姓名": "Name", "大小": "Size",
    "日期": "Date", "时间": "Time", "合计": "Total", "总计": "Total", "金额": "Amount",
    "价格": "Price", "数量": "Quantity", "单价": "Unit price", "备注": "Notes",
    "编号": "No.", "序号": "No.", "地区": "Region", "负责人": "Owner",
    "处理中": "In progress", "进行中": "In progress", "待确认": "To be confirmed",
    "待处理": "Pending", "涨跌": "Change", "涨跌幅": "Change (%)", "成交额": "Turnover",
    "现价": "Current price", "股票": "Stock",
    "登录": "Sign in", "退出登录": "Sign out", "注册": "Sign up", "了解更多": "Learn more",
    "收到": "Got it",
  ]
}
