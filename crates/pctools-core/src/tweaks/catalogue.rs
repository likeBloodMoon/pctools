//! The tweaks. Values checked against Microsoft's policy documentation where
//! a policy exists, and against what Windows 11 25H2 writes when you flip
//! the same switch in Settings.
//!
//! Left out on purpose: the Widgets taskbar button and other values the
//! UserChoice Protection Driver (UCPD) blocks, "Take ownership" in the
//! right-click menu (it changes permissions with no way back), the old Copilot policy that
//! Microsoft has deprecated, Edge policies (they make Edge say it is
//! "managed by your organization"), and anything that weakens security.

use super::{After, Category, Hive, Setting, Tweak, Want};

const ADV: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced";
const CDM: &str = r"Software\Microsoft\Windows\CurrentVersion\ContentDeliveryManager";
const BLOCKED: &str = r"Software\Microsoft\Windows\CurrentVersion\Shell Extensions\Blocked";
const COPY_TO: &str = "{C2FBB630-2971-11D1-A18C-00C04FD75D13}";
const MOVE_TO: &str = "{C2FBB631-2971-11D1-A18C-00C04FD75D13}";
const PHOTO_VIEWER: &str = r"SOFTWARE\Microsoft\Windows Photo Viewer\Capabilities\FileAssociations";
const AI_USER: &str = r"Software\Policies\Microsoft\Windows\WindowsAI";
const AI_MACHINE: &str = r"SOFTWARE\Policies\Microsoft\Windows\WindowsAI";

const fn user(key: &'static str, name: &'static str, on: Want, off: Want) -> Setting {
    Setting {
        hive: Hive::User,
        key,
        name,
        on,
        off,
    }
}

const fn machine(key: &'static str, name: &'static str, on: Want, off: Want) -> Setting {
    Setting {
        hive: Hive::Machine,
        key,
        name,
        on,
        off,
    }
}

use Want::{Absent, Dword, NoKey, Str};

const fn tweak(
    id: &'static str,
    title: &'static str,
    description: &'static str,
    category: Category,
    after: After,
    settings: &'static [Setting],
) -> Tweak {
    Tweak {
        id,
        title,
        description,
        category,
        settings,
        after,
        pro_only: false,
    }
}

pub const TWEAKS: &[Tweak] = &[
    // ---------------------------------------------------------- privacy ---
    tweak(
        "advertising-id",
        "Turn off the advertising ID",
        "Apps can no longer use an ID tied to you to show personalised ads.",
        Category::Privacy,
        After::Now,
        &[user(
            r"Software\Microsoft\Windows\CurrentVersion\AdvertisingInfo",
            "Enabled",
            Dword(0),
            Dword(1),
        )],
    ),
    tweak(
        "tailored-experiences",
        "No tailored experiences",
        "Microsoft stops using your diagnostic data for tips, ads and recommendations.",
        Category::Privacy,
        After::Now,
        &[user(
            r"Software\Microsoft\Windows\CurrentVersion\Privacy",
            "TailoredExperiencesWithDiagnosticDataEnabled",
            Dword(0),
            Dword(1),
        )],
    ),
    tweak(
        "diagnostic-data",
        "Send only required diagnostic data",
        "The minimum Windows Home and Pro allow. Optional data (browsing in Edge, app usage, typing) is no longer sent.",
        Category::Privacy,
        After::Restart,
        &[machine(
            r"SOFTWARE\Policies\Microsoft\Windows\DataCollection",
            "AllowTelemetry",
            Dword(1),
            Absent,
        )],
    ),
    tweak(
        "activity-history",
        "Turn off activity history",
        "Windows stops recording which apps and files you used and stops uploading that list. Clipboard history keeps working.",
        Category::Privacy,
        After::Restart,
        &[
            machine(
                r"SOFTWARE\Policies\Microsoft\Windows\System",
                "PublishUserActivities",
                Dword(0),
                Absent,
            ),
            machine(
                r"SOFTWARE\Policies\Microsoft\Windows\System",
                "UploadUserActivities",
                Dword(0),
                Absent,
            ),
        ],
    ),
    tweak(
        "feedback-prompts",
        "No feedback requests",
        "Windows stops asking how you like it.",
        Category::Privacy,
        After::Now,
        &[user(r"Software\Microsoft\Siuf\Rules", "NumberOfSIUFInPeriod", Dword(0), Absent)],
    ),
    tweak(
        "typing-data",
        "Keep typing and handwriting on this PC",
        "Stops sending typing and inking samples to Microsoft and stops building a word list from your contacts.",
        Category::Privacy,
        After::Now,
        &[
            user(r"Software\Microsoft\Input\TIPC", "Enabled", Dword(0), Dword(1)),
            user(
                r"Software\Microsoft\InputPersonalization",
                "RestrictImplicitInkCollection",
                Dword(1),
                Absent,
            ),
            user(
                r"Software\Microsoft\InputPersonalization",
                "RestrictImplicitTextCollection",
                Dword(1),
                Absent,
            ),
            user(
                r"Software\Microsoft\InputPersonalization\TrainedDataStore",
                "HarvestContacts",
                Dword(0),
                Dword(1),
            ),
        ],
    ),
    tweak(
        "online-speech",
        "Turn off online speech recognition",
        "Voice typing and dictation stop sending audio to Microsoft. Offline voice access still works.",
        Category::Privacy,
        After::Now,
        &[user(
            r"Software\Microsoft\Speech_OneCore\Settings\OnlineSpeechPrivacy",
            "HasAccepted",
            Dword(0),
            Dword(1),
        )],
    ),
    tweak(
        "app-launch-tracking",
        "Stop tracking app launches",
        "Start no longer learns which apps you open. The \"Most used\" list in Start goes away with it.",
        Category::Privacy,
        After::Explorer,
        &[user(ADV, "Start_TrackProgs", Dword(0), Dword(1))],
    ),
    tweak(
        "location",
        "Turn off location for all apps",
        "No app can ask where you are. Maps, weather by location and Find My Device stop working, and so does the Wi-Fi scan on PC Tools' Network page.",
        Category::Privacy,
        After::Now,
        &[machine(
            r"SOFTWARE\Microsoft\Windows\CurrentVersion\CapabilityAccessManager\ConsentStore\location",
            "Value",
            Str("Deny"),
            Str("Allow"),
        )],
    ),
    // ------------------------------------------------- ads and suggestions ---
    tweak(
        "start-suggestions",
        "No suggested apps or tips in Start",
        "Removes promoted apps and tips from Start, and stops Windows installing suggested apps on its own.",
        Category::Ads,
        After::Explorer,
        &[
            user(CDM, "SystemPaneSuggestionsEnabled", Dword(0), Absent),
            user(CDM, "SubscribedContent-338388Enabled", Dword(0), Absent),
            user(CDM, "SilentInstalledAppsEnabled", Dword(0), Absent),
            user(ADV, "Start_IrisRecommendations", Dword(0), Absent),
            user(ADV, "Start_AccountNotifications", Dword(0), Absent),
        ],
    ),
    tweak(
        "windows-tips",
        "No tips and tricks",
        "Windows stops popping up tips about itself.",
        Category::Ads,
        After::Now,
        &[
            user(CDM, "SubscribedContent-338389Enabled", Dword(0), Absent),
            user(CDM, "SoftLandingEnabled", Dword(0), Absent),
            user(
                r"Software\Microsoft\Windows\CurrentVersion\Notifications\Settings\Windows.SystemToast.Suggested",
                "Enabled",
                Dword(0),
                Absent,
            ),
        ],
    ),
    tweak(
        "settings-suggestions",
        "No suggestions in Settings",
        "Removes suggested content and Microsoft 365 offers from the Settings app.",
        Category::Ads,
        After::Now,
        &[
            user(CDM, "SubscribedContent-338393Enabled", Dword(0), Absent),
            user(CDM, "SubscribedContent-353694Enabled", Dword(0), Absent),
            user(CDM, "SubscribedContent-353696Enabled", Dword(0), Absent),
        ],
    ),
    tweak(
        "setup-nags",
        "No \"finish setting up\" screens",
        "Stops the welcome screens after updates and the reminders to finish setting up your device with Microsoft services.",
        Category::Ads,
        After::Now,
        &[
            user(CDM, "SubscribedContent-310093Enabled", Dword(0), Absent),
            user(
                r"Software\Microsoft\Windows\CurrentVersion\UserProfileEngagement",
                "ScoobeSystemSettingEnabled",
                Dword(0),
                Absent,
            ),
        ],
    ),
    tweak(
        "lock-screen-tips",
        "No tips on the lock screen",
        "Removes the facts, tips and ads layered over the lock screen picture.",
        Category::Ads,
        After::Now,
        &[
            user(CDM, "SubscribedContent-338387Enabled", Dword(0), Absent),
            user(CDM, "RotatingLockScreenOverlayEnabled", Dword(0), Absent),
        ],
    ),
    tweak(
        "explorer-ads",
        "No OneDrive and Microsoft 365 ads in Explorer",
        "Removes the banners File Explorer shows about storage and subscriptions.",
        Category::Ads,
        After::Explorer,
        &[user(ADV, "ShowSyncProviderNotifications", Dword(0), Absent)],
    ),
    tweak(
        "web-search",
        "No web results in Windows search",
        "Searching from Start or the taskbar finds files, apps and settings only, without Bing. This also hides recent searches.",
        Category::Ads,
        After::Explorer,
        &[
            user(
                r"Software\Microsoft\Windows\CurrentVersion\Search",
                "BingSearchEnabled",
                Dword(0),
                Absent,
            ),
            user(
                r"Software\Policies\Microsoft\Windows\Explorer",
                "DisableSearchBoxSuggestions",
                Dword(1),
                Absent,
            ),
        ],
    ),
    // --------------------------------------------------------------- AI ---
    tweak(
        "recall",
        "Turn off Recall",
        "Windows will not save snapshots of your screen, and Recall cannot be turned on. Only Copilot+ PCs have Recall.",
        Category::Ai,
        After::Restart,
        &[
            machine(AI_MACHINE, "AllowRecallEnablement", Dword(0), Absent),
            machine(AI_MACHINE, "DisableAIDataAnalysis", Dword(1), Absent),
            user(AI_USER, "DisableAIDataAnalysis", Dword(1), Absent),
        ],
    ),
    tweak(
        "click-to-do",
        "Turn off Click to Do",
        "Removes the AI actions that appear for text and images on screen (Windows key + click).",
        Category::Ai,
        After::SignOut,
        &[
            machine(AI_MACHINE, "DisableClickToDo", Dword(1), Absent),
            user(AI_USER, "DisableClickToDo", Dword(1), Absent),
        ],
    ),
    tweak(
        "notepad-ai",
        "No AI in Notepad",
        "Removes Copilot rewrite and summarise from Notepad.",
        Category::Ai,
        After::Now,
        &[machine(r"SOFTWARE\Policies\WindowsNotepad", "DisableAIFeatures", Dword(1), Absent)],
    ),
    tweak(
        "paint-ai",
        "No AI in Paint",
        "Removes Cocreator, Image Creator, generative fill and erase, and background removal from Paint.",
        Category::Ai,
        After::Now,
        &[
            machine(
                r"SOFTWARE\Microsoft\Windows\CurrentVersion\Policies\Paint",
                "DisableCocreator",
                Dword(1),
                Absent,
            ),
            machine(
                r"SOFTWARE\Microsoft\Windows\CurrentVersion\Policies\Paint",
                "DisableImageCreator",
                Dword(1),
                Absent,
            ),
            machine(
                r"SOFTWARE\Microsoft\Windows\CurrentVersion\Policies\Paint",
                "DisableGenerativeFill",
                Dword(1),
                Absent,
            ),
            machine(
                r"SOFTWARE\Microsoft\Windows\CurrentVersion\Policies\Paint",
                "DisableGenerativeErase",
                Dword(1),
                Absent,
            ),
            machine(
                r"SOFTWARE\Microsoft\Windows\CurrentVersion\Policies\Paint",
                "DisableRemoveBackground",
                Dword(1),
                Absent,
            ),
        ],
    ),
    tweak(
        "widgets",
        "Turn off Widgets",
        "Removes the Widgets board, its taskbar button and the news feed, and the weather on the lock screen. Newer builds of Windows 11 may refuse it; then turn Widgets off in Settings, Personalization, Taskbar.",
        Category::Ai,
        After::SignOut,
        &[machine(
            r"SOFTWARE\Policies\Microsoft\Dsh",
            "AllowNewsAndInterests",
            Dword(0),
            Absent,
        )],
    ),
    // --------------------------------------------------------- Explorer ---
    tweak(
        "file-extensions",
        "Show file extensions",
        "Shows .exe, .pdf and the rest, so \"invoice.pdf.exe\" can't pass for a PDF.",
        Category::Explorer,
        After::Now,
        &[user(ADV, "HideFileExt", Dword(0), Dword(1))],
    ),
    tweak(
        "hidden-files",
        "Show hidden files",
        "Shows hidden files and folders, such as AppData. Protected system files stay hidden.",
        Category::Explorer,
        After::Now,
        &[user(ADV, "Hidden", Dword(1), Dword(2))],
    ),
    tweak(
        "classic-context-menu",
        "Full right-click menu",
        "Right-clicking shows every option straight away, without \"Show more options\".",
        Category::Explorer,
        After::Explorer,
        &[user(
            r"Software\Classes\CLSID\{86ca1aa0-34aa-4e8b-a509-50c905bae2a2}\InprocServer32",
            "",
            Str(""),
            NoKey(r"Software\Classes\CLSID\{86ca1aa0-34aa-4e8b-a509-50c905bae2a2}"),
        )],
    ),
    tweak(
        "open-to-this-pc",
        "Open Explorer to This PC",
        "File Explorer starts on your drives instead of Home.",
        Category::Explorer,
        After::Now,
        &[user(ADV, "LaunchTo", Dword(1), Absent)],
    ),
    tweak(
        "hide-gallery",
        "Hide Gallery",
        "Removes Gallery from the side of File Explorer.",
        Category::Explorer,
        After::Explorer,
        &[user(
            r"Software\Classes\CLSID\{e88865ea-0e1c-4e20-9aa6-edcd0212c87c}",
            "System.IsPinnedToNameSpaceTree",
            Dword(0),
            NoKey(r"Software\Classes\CLSID\{e88865ea-0e1c-4e20-9aa6-edcd0212c87c}"),
        )],
    ),
    tweak(
        "hide-home",
        "Hide Home",
        "Removes Home from the side of File Explorer. Best with \"Open Explorer to This PC\".",
        Category::Explorer,
        After::Explorer,
        &[user(
            r"Software\Classes\CLSID\{f874310e-b6b7-47dc-bc84-b9e6b38f5903}",
            "System.IsPinnedToNameSpaceTree",
            Dword(0),
            NoKey(r"Software\Classes\CLSID\{f874310e-b6b7-47dc-bc84-b9e6b38f5903}"),
        )],
    ),
    tweak(
        "compact-view",
        "Compact view",
        "Less space between files in File Explorer, so more of them fit.",
        Category::Explorer,
        After::Now,
        &[user(ADV, "UseCompactMode", Dword(1), Absent)],
    ),
    tweak(
        "no-item-checkboxes",
        "No check boxes on files",
        "Files are selected with Ctrl and Shift, without the box that appears beside each one.",
        Category::Explorer,
        After::Explorer,
        &[user(ADV, "AutoCheckSelect", Dword(0), Absent)],
    ),
    tweak(
        "no-folder-guessing",
        "Same layout for every folder",
        "Explorer stops looking through a folder's files to choose a layout for pictures, music or documents. Big folders such as Downloads can open sooner. Layouts Explorer already remembers for a folder stay.",
        Category::Explorer,
        After::Explorer,
        &[user(
            r"Software\Classes\Local Settings\Software\Microsoft\Windows\Shell\Bags\AllFolders\Shell",
            "FolderType",
            Str("NotSpecified"),
            Absent,
        )],
    ),
    tweak(
        "no-shortcut-suffix",
        "No \"- Shortcut\" in new shortcuts",
        "A new shortcut gets the name of what it opens. Shortcuts you already have keep theirs.",
        Category::Explorer,
        After::Now,
        &[user(
            r"Software\Microsoft\Windows\CurrentVersion\Explorer\NamingTemplates",
            "ShortcutNameTemplate",
            Str("\"%s.lnk\""),
            Absent,
        )],
    ),
    tweak(
        "copy-details",
        "Copying shows its details",
        "The copy window opens with the speed graph, the file name and what is left, without clicking More details.",
        Category::Explorer,
        After::Now,
        &[user(
            r"Software\Microsoft\Windows\CurrentVersion\Explorer\OperationStatusManager",
            "EnthusiastMode",
            Dword(1),
            Absent,
        )],
    ),
    // ------------------------------------------------ right-click menu ---
    tweak(
        "copy-to-folder",
        "Add \"Copy to folder\"",
        "Right-click files or folders and pick where a copy goes. On Windows 11 it is under \"Show more options\" unless the full menu is on. In a few older programs, opening an attachment can bring up its window by mistake.",
        Category::Menu,
        After::Now,
        &[user(
            r"Software\Classes\AllFilesystemObjects\shellex\ContextMenuHandlers\{C2FBB630-2971-11D1-A18C-00C04FD75D13}",
            "",
            Str(COPY_TO),
            NoKey(r"Software\Classes\AllFilesystemObjects\shellex\ContextMenuHandlers\{C2FBB630-2971-11D1-A18C-00C04FD75D13}"),
        )],
    ),
    tweak(
        "move-to-folder",
        "Add \"Move to folder\"",
        "Right-click files or folders and pick where they move to. On Windows 11 it is under \"Show more options\" unless the full menu is on. In a few older programs, opening an attachment can bring up its window by mistake.",
        Category::Menu,
        After::Now,
        &[user(
            r"Software\Classes\AllFilesystemObjects\shellex\ContextMenuHandlers\{C2FBB631-2971-11D1-A18C-00C04FD75D13}",
            "",
            Str(MOVE_TO),
            NoKey(r"Software\Classes\AllFilesystemObjects\shellex\ContextMenuHandlers\{C2FBB631-2971-11D1-A18C-00C04FD75D13}"),
        )],
    ),
    tweak(
        "command-prompt-here",
        "Add \"Open Command Prompt here\"",
        "Right-click a folder, a drive or the empty space in a folder to open Command Prompt there. On Windows 11 it is under \"Show more options\" unless the full menu is on.",
        Category::Menu,
        After::Now,
        &[
            user(
                r"Software\Classes\Directory\shell\PCTools.Cmd",
                "",
                Str("Open Command Prompt here"),
                NoKey(r"Software\Classes\Directory\shell\PCTools.Cmd"),
            ),
            user(
                r"Software\Classes\Directory\shell\PCTools.Cmd",
                "Icon",
                Str("cmd.exe"),
                NoKey(r"Software\Classes\Directory\shell\PCTools.Cmd"),
            ),
            user(
                r"Software\Classes\Directory\shell\PCTools.Cmd\command",
                "",
                Str("cmd.exe /s /k pushd \"%V\""),
                NoKey(r"Software\Classes\Directory\shell\PCTools.Cmd"),
            ),
            user(
                r"Software\Classes\Directory\Background\shell\PCTools.Cmd",
                "",
                Str("Open Command Prompt here"),
                NoKey(r"Software\Classes\Directory\Background\shell\PCTools.Cmd"),
            ),
            user(
                r"Software\Classes\Directory\Background\shell\PCTools.Cmd",
                "Icon",
                Str("cmd.exe"),
                NoKey(r"Software\Classes\Directory\Background\shell\PCTools.Cmd"),
            ),
            user(
                r"Software\Classes\Directory\Background\shell\PCTools.Cmd\command",
                "",
                Str("cmd.exe /s /k pushd \"%V\""),
                NoKey(r"Software\Classes\Directory\Background\shell\PCTools.Cmd"),
            ),
            user(
                r"Software\Classes\Drive\shell\PCTools.Cmd",
                "",
                Str("Open Command Prompt here"),
                NoKey(r"Software\Classes\Drive\shell\PCTools.Cmd"),
            ),
            user(
                r"Software\Classes\Drive\shell\PCTools.Cmd",
                "Icon",
                Str("cmd.exe"),
                NoKey(r"Software\Classes\Drive\shell\PCTools.Cmd"),
            ),
            user(
                r"Software\Classes\Drive\shell\PCTools.Cmd\command",
                "",
                Str("cmd.exe /s /k pushd \"%V\""),
                NoKey(r"Software\Classes\Drive\shell\PCTools.Cmd"),
            ),
        ],
    ),
    tweak(
        "hide-ask-copilot",
        "Hide \"Ask Copilot\"",
        "Removes the entry the Copilot app adds when you right-click a file. The app itself stays.",
        Category::Menu,
        After::Explorer,
        &[user(BLOCKED, "{CB3B0003-8088-4EDE-8769-8B354AB2FF8C}", Str(""), Absent)],
    ),
    tweak(
        "hide-edit-with",
        "Hide \"Edit with\" Notepad, Paint and Clipchamp",
        "Removes the three entries from the right-click menu. The apps stay, and Open with still lists them.",
        Category::Menu,
        After::Explorer,
        &[
            user(BLOCKED, "{CA6CC9F1-867A-481E-951E-A28C5E4F01EA}", Str(""), Absent),
            user(BLOCKED, "{2430F218-B743-4FD6-97BF-5C76541B4AE9}", Str(""), Absent),
            user(BLOCKED, "{8BCF599D-B158-450F-B4C2-430932F2AF2F}", Str(""), Absent),
        ],
    ),
    tweak(
        "hide-cast-to-device",
        "Hide \"Cast to Device\"",
        "Removes the entry that sends music, pictures and videos to a TV. Casting from Quick Settings (Windows key + K) still works.",
        Category::Menu,
        After::Explorer,
        &[user(BLOCKED, "{7AD84985-87B4-4a16-BE58-8B72A5B390F7}", Str(""), Absent)],
    ),
    tweak(
        "hide-give-access",
        "Hide \"Give access to\"",
        "Removes the network sharing entry. Folders already shared stay shared, and a folder's Properties can still share it.",
        Category::Menu,
        After::Explorer,
        &[user(BLOCKED, "{f81e9010-6ea4-11ce-a7ff-00aa003ca9f6}", Str(""), Absent)],
    ),
    tweak(
        "no-store-lookup",
        "No Store search for unknown files",
        "Opening a file nothing is set up for goes straight to your own programs, without offering to look in the Microsoft Store.",
        Category::Menu,
        After::SignOut,
        &[user(
            r"Software\Policies\Microsoft\Windows\Explorer",
            "NoUseStoreOpenWith",
            Dword(1),
            Absent,
        )],
    ),
    // ---------------------------------------------------- taskbar, Start ---
    tweak(
        "taskbar-left",
        "Taskbar icons on the left",
        "Moves Start and the taskbar icons to the left, as in Windows 10.",
        Category::Taskbar,
        After::Now,
        &[user(ADV, "TaskbarAl", Dword(0), Absent)],
    ),
    tweak(
        "hide-task-view",
        "Hide the Task View button",
        "Windows key + Tab still opens Task View.",
        Category::Taskbar,
        After::Now,
        &[user(ADV, "ShowTaskViewButton", Dword(0), Absent)],
    ),
    tweak(
        "search-icon",
        "Search as an icon",
        "Replaces the wide search box on the taskbar with a magnifier icon.",
        Category::Taskbar,
        After::Now,
        &[user(
            r"Software\Microsoft\Windows\CurrentVersion\Search",
            "SearchboxTaskbarMode",
            Dword(1),
            Absent,
        )],
    ),
    tweak(
        "end-task",
        "\"End task\" on the taskbar",
        "Right-clicking a taskbar app offers End task, so a frozen app closes without Task Manager.",
        Category::Taskbar,
        After::Now,
        &[user(
            r"Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced\TaskbarDeveloperSettings",
            "TaskbarEndTask",
            Dword(1),
            Absent,
        )],
    ),
    Tweak {
        pro_only: true,
        ..tweak(
            "hide-recommended",
            "Hide Recommended in Start",
            "Removes the Recommended section (recent files and suggestions) from Start. Windows Home ignores this policy.",
            Category::Taskbar,
            After::Explorer,
            &[user(
                r"Software\Policies\Microsoft\Windows\Explorer",
                "HideRecommendedSection",
                Dword(1),
                Absent,
            )],
        )
    },
    tweak(
        "phone-link-start",
        "No Phone Link in Start",
        "Removes the phone panel next to Start.",
        Category::Taskbar,
        After::Explorer,
        &[user(
            r"Software\Microsoft\Windows\CurrentVersion\Start\Companions\Microsoft.YourPhone_8wekyb3d8bbwe",
            "IsEnabled",
            Dword(0),
            Absent,
        )],
    ),
    tweak(
        "battery-percentage",
        "Battery percentage on the taskbar",
        "Shows the number next to the battery icon. Laptops only.",
        Category::Taskbar,
        After::Explorer,
        &[user(ADV, "IsBatteryPercentageEnabled", Dword(1), Absent)],
    ),
    tweak(
        "taskbar-labels",
        "Never combine taskbar buttons",
        "Every window gets its own taskbar button with its name, as long as there is room. Needs Windows 10, or Windows 11 23H2 or later.",
        Category::Taskbar,
        After::Explorer,
        &[
            user(ADV, "TaskbarGlomLevel", Dword(2), Absent),
            user(ADV, "MMTaskbarGlomLevel", Dword(2), Absent),
        ],
    ),
    tweak(
        "clock-seconds",
        "Seconds on the taskbar clock",
        "The clock counts seconds, which uses a little more battery on a laptop.",
        Category::Taskbar,
        After::Explorer,
        &[user(ADV, "ShowSecondsInSystemClock", Dword(1), Absent)],
    ),
    // ---------------------------------------------- sound and Bluetooth ---
    tweak(
        "absolute-volume",
        "Turn off Bluetooth absolute volume",
        "Windows and your headphones or speaker keep a volume of their own, instead of one slider moving both. Try it when Bluetooth sound is far too loud, too quiet or stuck at one level.",
        Category::Sound,
        After::Restart,
        &[machine(
            r"SYSTEM\CurrentControlSet\Control\Bluetooth\Audio\AVRCP\CT",
            "DisableAbsoluteVolume",
            Dword(1),
            Absent,
        )],
    ),
    tweak(
        "no-call-ducking",
        "Keep the volume up during calls",
        "Windows no longer turns music and games down when a call starts.",
        Category::Sound,
        After::SignOut,
        &[user(
            r"Software\Microsoft\Multimedia\Audio",
            "UserDuckingPreference",
            Dword(3),
            Absent,
        )],
    ),
    tweak(
        "no-startup-sound",
        "No startup sound",
        "Windows starts silently.",
        Category::Sound,
        After::Restart,
        &[machine(
            r"SOFTWARE\Microsoft\Windows\CurrentVersion\Policies\System",
            "DisableStartupSound",
            Dword(1),
            Absent,
        )],
    ),
    // ------------------------------------------------- gaming and input ---
    tweak(
        "background-recording",
        "Turn off background game recording",
        "Stops the Game Bar recording the last minutes of play in the background, which costs a few frames. Screenshots and manual recording still work.",
        Category::Gaming,
        After::Now,
        &[
            user(r"System\GameConfigStore", "GameDVR_Enabled", Dword(0), Dword(1)),
            user(
                r"Software\Microsoft\Windows\CurrentVersion\GameDVR",
                "AppCaptureEnabled",
                Dword(0),
                Absent,
            ),
        ],
    ),
    tweak(
        "mouse-acceleration",
        "Turn off mouse acceleration",
        "\"Enhance pointer precision\" off: the pointer moves the same distance however fast you move the mouse. Most gamers prefer this.",
        Category::Gaming,
        After::SignOut,
        &[
            user(r"Control Panel\Mouse", "MouseSpeed", Str("0"), Str("1")),
            user(r"Control Panel\Mouse", "MouseThreshold1", Str("0"), Str("6")),
            user(r"Control Panel\Mouse", "MouseThreshold2", Str("0"), Str("10")),
        ],
    ),
    tweak(
        "sticky-keys-shortcut",
        "No Sticky Keys pop-up",
        "Pressing Shift five times no longer asks about Sticky Keys. Sticky Keys itself stays available in Settings.",
        Category::Gaming,
        After::SignOut,
        &[user(r"Control Panel\Accessibility\StickyKeys", "Flags", Str("506"), Str("510"))],
    ),
    tweak(
        "print-screen",
        "Print Screen just copies the screen",
        "The Print Screen key copies the whole screen as before, instead of opening the Snipping Tool. Windows key + Shift + S still opens it.",
        Category::Gaming,
        After::SignOut,
        &[user(
            r"Control Panel\Keyboard",
            "PrintScreenKeyForSnippingEnabled",
            Dword(0),
            Absent,
        )],
    ),
    // ----------------------------------------------------- look and feel ---
    tweak(
        "dark-mode",
        "Dark mode",
        "Dark Windows and dark apps.",
        Category::Look,
        After::Now,
        &[
            user(
                r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize",
                "AppsUseLightTheme",
                Dword(0),
                Dword(1),
            ),
            user(
                r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize",
                "SystemUsesLightTheme",
                Dword(0),
                Dword(1),
            ),
        ],
    ),
    tweak(
        "no-transparency",
        "Turn off transparency",
        "Solid taskbar, Start and windows. Slightly lighter on old graphics chips.",
        Category::Look,
        After::Now,
        &[user(
            r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize",
            "EnableTransparency",
            Dword(0),
            Dword(1),
        )],
    ),
    tweak(
        "no-startup-delay",
        "No delay for startup apps",
        "Windows normally waits a few seconds after sign-in before starting startup apps. This starts them at once.",
        Category::Look,
        After::SignOut,
        &[
            user(
                r"Software\Microsoft\Windows\CurrentVersion\Explorer\Serialize",
                "Startupdelayinmsec",
                Dword(0),
                Absent,
            ),
            user(
                r"Software\Microsoft\Windows\CurrentVersion\Explorer\Serialize",
                "WaitForIdleState",
                Dword(0),
                Absent,
            ),
        ],
    ),
    tweak(
        "no-snap-flyout",
        "No layouts on the maximize button",
        "Resting the pointer on a window's maximize button no longer opens the snap layouts. Windows key + Z still does.",
        Category::Look,
        After::Explorer,
        &[user(ADV, "EnableSnapAssistFlyout", Dword(0), Absent)],
    ),
    tweak(
        "wallpaper-quality",
        "Wallpaper in full quality",
        "Windows recompresses a JPEG wallpaper to save space. This keeps it at the best quality, from the next time you set one.",
        Category::Look,
        After::SignOut,
        &[user(r"Control Panel\Desktop", "JPEGImportQuality", Dword(100), Absent)],
    ),
    tweak(
        "clear-sign-in",
        "No blur on the sign-in screen",
        "The picture behind the sign-in box stays sharp.",
        Category::Look,
        After::SignOut,
        &[machine(
            r"SOFTWARE\Policies\Microsoft\Windows\System",
            "DisableAcrylicBackgroundOnLogon",
            Dword(1),
            Absent,
        )],
    ),
    // ----------------------------------------------------------- system ---
    tweak(
        "no-fast-startup",
        "Turn off Fast Startup",
        "Shut down really shuts down, so updates and drivers load cleanly and dual-boot drives aren't left locked. Cold boots take a few seconds longer.",
        Category::System,
        After::Restart,
        &[machine(
            r"SYSTEM\CurrentControlSet\Control\Session Manager\Power",
            "HiberbootEnabled",
            Dword(0),
            Dword(1),
        )],
    ),
    tweak(
        "long-paths",
        "Allow long file paths",
        "Programs that support it can use paths longer than 260 characters. Helps with deep project folders.",
        Category::System,
        After::Now,
        &[machine(
            r"SYSTEM\CurrentControlSet\Control\FileSystem",
            "LongPathsEnabled",
            Dword(1),
            Dword(0),
        )],
    ),
    tweak(
        "detailed-bsod",
        "Detailed blue screens",
        "A blue screen shows the error parameters instead of only a sad face, which helps when looking up the cause.",
        Category::System,
        After::Restart,
        &[machine(
            r"SYSTEM\CurrentControlSet\Control\CrashControl",
            "DisplayParameters",
            Dword(1),
            Absent,
        )],
    ),
    tweak(
        "verbose-status",
        "Show what Windows is doing at startup",
        "Sign-in and shutdown show messages such as \"Applying computer settings\" instead of a spinner, so a slow step can be named.",
        Category::System,
        After::Restart,
        &[machine(
            r"SOFTWARE\Microsoft\Windows\CurrentVersion\Policies\System",
            "VerboseStatus",
            Dword(1),
            Absent,
        )],
    ),
    tweak(
        "photo-viewer",
        "Bring back Windows Photo Viewer",
        "Offers the Windows 7 picture viewer, which is still part of Windows, under Open with and in Default apps for JPG, PNG, BMP and GIF. An animated GIF shows its first frame only.",
        Category::System,
        After::Now,
        &[
            machine(PHOTO_VIEWER, ".jpg", Str("PhotoViewer.FileAssoc.Tiff"), Absent),
            machine(PHOTO_VIEWER, ".jpeg", Str("PhotoViewer.FileAssoc.Tiff"), Absent),
            machine(PHOTO_VIEWER, ".png", Str("PhotoViewer.FileAssoc.Tiff"), Absent),
            machine(PHOTO_VIEWER, ".bmp", Str("PhotoViewer.FileAssoc.Tiff"), Absent),
            machine(PHOTO_VIEWER, ".gif", Str("PhotoViewer.FileAssoc.Tiff"), Absent),
        ],
    ),
    tweak(
        "classic-notepad",
        "Offer classic Notepad under Open with",
        "Windows 11 still has the Notepad without tabs and AI, but keeps it off the Open with list. While the new Notepad is installed, also turn it off under App execution aliases in Settings.",
        Category::System,
        After::Now,
        &[machine(r"SOFTWARE\Classes\Applications\notepad.exe", "NoOpenWith", Absent, Str(""))],
    ),
];

pub fn find(id: &str) -> Option<&'static Tweak> {
    TWEAKS.iter().find(|t| t.id.eq_ignore_ascii_case(id))
}
