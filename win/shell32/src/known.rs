//! The known folders: their GUIDs, the CSIDLs that name them too, and where
//! they are, as measured on Windows 11 with one user. GUIDs that are not
//! here give what unknown ones do.

use opos_com::{Guid, guid};

/// What a folder's path starts with.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Base {
    /// The system drive.
    Drive,
    /// The user's folder.
    Profile,
    Roaming,
    Local,
    ProgramData,
    Public,
}

/// Whether a folder is there.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Is {
    /// Windows has it from the start: made here when it is first asked for.
    Usual,
    /// The system's own: named without a look at the disk.
    Fixed,
    /// There only if somebody made it.
    Asked,
    /// No folder of the disk (the Computer, the Recycle Bin).
    Virtual,
}

pub struct Folder {
    /// Its KNOWNFOLDERID.
    pub id: Guid,
    /// The CSIDLs it has.
    pub numbers: &'static [u8],
    pub base: Base,
    /// Its place below `base`.
    pub path: &'static str,
    pub is: Is,
}

use Base::{Drive, Local, Profile, ProgramData, Public, Roaming};
use Is::{Asked, Fixed, Usual, Virtual};

pub static FOLDERS: &[Folder] = &[
    Folder { id: guid("D20BEEC4-5CA8-4905-AE3B-BF251EA09B53"), numbers: &[0x12], base: Drive, path: "", is: Virtual }, // NetworkFolder
    Folder { id: guid("0AC0837C-BBF8-452A-850D-79D08E667CA7"), numbers: &[0x11], base: Drive, path: "", is: Virtual }, // ComputerFolder
    Folder { id: guid("4D9F7874-4E0C-4904-967B-40B0D20C3E4B"), numbers: &[0x01], base: Drive, path: "", is: Virtual }, // InternetFolder
    Folder { id: guid("82A74AEB-AEB4-465C-A014-D097EE346D63"), numbers: &[0x03], base: Drive, path: "", is: Virtual }, // ControlPanelFolder
    Folder { id: guid("76FC4E2D-D6AD-4519-A663-37BD56068185"), numbers: &[0x04], base: Drive, path: "", is: Virtual }, // PrintersFolder
    Folder { id: guid("43668BF8-C14E-49B2-97C9-747784D784B7"), numbers: &[], base: Drive, path: "", is: Virtual }, // SyncManagerFolder
    Folder { id: guid("0F214138-B1D3-4A90-BBA9-27CBC0C5389A"), numbers: &[], base: Drive, path: "", is: Virtual }, // SyncSetupFolder
    Folder { id: guid("4BFEFB45-347D-4006-A5BE-AC0CB0567192"), numbers: &[], base: Drive, path: "", is: Virtual }, // ConflictFolder
    Folder { id: guid("289A9A43-BE44-4057-A41B-587A76D7E7F9"), numbers: &[], base: Drive, path: "", is: Virtual }, // SyncResultsFolder
    Folder { id: guid("B7534046-3ECB-4C18-BE4E-64CD4CB7D6AC"), numbers: &[0x0A], base: Drive, path: "", is: Virtual }, // RecycleBinFolder
    Folder { id: guid("6F0CD92B-2E97-45D1-88FF-B0D186B8DEDD"), numbers: &[0x31], base: Drive, path: "", is: Virtual }, // ConnectionsFolder
    Folder { id: guid("FD228CB7-AE11-4AE3-864C-16F3910AB8FE"), numbers: &[0x14], base: Drive, path: r"Windows\Fonts", is: Fixed }, // Fonts
    Folder { id: guid("B4BFCC3A-DB2C-424C-B029-7FE99A87C641"), numbers: &[0x00, 0x10], base: Profile, path: "Desktop", is: Usual }, // Desktop
    Folder { id: guid("B97D20BB-F46A-4C97-BA10-5E3608430854"), numbers: &[0x07, 0x1D], base: Roaming, path: r"Microsoft\Windows\Start Menu\Programs\Startup", is: Usual }, // Startup
    Folder { id: guid("A77F5D77-2E2B-44C3-A6A2-ABA601054A51"), numbers: &[0x02], base: Roaming, path: r"Microsoft\Windows\Start Menu\Programs", is: Usual }, // Programs
    Folder { id: guid("625B53C3-AB48-4EC1-BA1F-A1EF4146FC19"), numbers: &[0x0B], base: Roaming, path: r"Microsoft\Windows\Start Menu", is: Usual }, // StartMenu
    Folder { id: guid("AE50C081-EBD2-438A-8655-8A092E34987A"), numbers: &[0x08], base: Roaming, path: r"Microsoft\Windows\Recent", is: Usual }, // Recent
    Folder { id: guid("8983036C-27C0-404B-8F08-102D10DCFD74"), numbers: &[0x09], base: Roaming, path: r"Microsoft\Windows\SendTo", is: Usual }, // SendTo
    Folder { id: guid("FDD39AD0-238F-46AF-ADB4-6C85480369C7"), numbers: &[0x05], base: Profile, path: "Documents", is: Usual }, // Documents
    Folder { id: guid("1777F761-68AD-4D8A-87BD-30B759FA33DD"), numbers: &[0x06, 0x1F], base: Profile, path: "Favorites", is: Usual }, // Favorites
    Folder { id: guid("C5ABBF53-E17F-4121-8900-86626FC2C973"), numbers: &[0x13], base: Roaming, path: r"Microsoft\Windows\Network Shortcuts", is: Usual }, // NetHood
    Folder { id: guid("9274BD8D-CFD1-41C3-B35E-B13F55A758F4"), numbers: &[0x1B], base: Roaming, path: r"Microsoft\Windows\Printer Shortcuts", is: Usual }, // PrintHood
    Folder { id: guid("A63293E8-664E-48DB-A079-DF759E0509F7"), numbers: &[0x15], base: Roaming, path: r"Microsoft\Windows\Templates", is: Usual }, // Templates
    Folder { id: guid("82A5EA35-D9CD-47C5-9629-E15D2F714E6E"), numbers: &[0x18, 0x1E], base: ProgramData, path: r"Microsoft\Windows\Start Menu\Programs\Startup", is: Usual }, // CommonStartup
    Folder { id: guid("0139D44E-6AFE-49F2-8690-3DAFCAE6FFB8"), numbers: &[0x17], base: ProgramData, path: r"Microsoft\Windows\Start Menu\Programs", is: Usual }, // CommonPrograms
    Folder { id: guid("A4115719-D62E-491D-AA7C-E74B8BE3B067"), numbers: &[0x16], base: ProgramData, path: r"Microsoft\Windows\Start Menu", is: Usual }, // CommonStartMenu
    Folder { id: guid("C4AA340D-F20F-4863-AFEF-F87EF2E6BA25"), numbers: &[0x19], base: Public, path: "Desktop", is: Usual }, // PublicDesktop
    Folder { id: guid("62AB5D82-FDC1-4DC3-A9DD-070D1D495D97"), numbers: &[0x23], base: ProgramData, path: "", is: Usual }, // ProgramData
    Folder { id: guid("B94237E7-57AC-4347-9151-B08C6C32D1F7"), numbers: &[0x2D], base: ProgramData, path: r"Microsoft\Windows\Templates", is: Usual }, // CommonTemplates
    Folder { id: guid("ED4824AF-DCE4-45A8-81E2-FC7965083634"), numbers: &[0x2E], base: Public, path: "Documents", is: Usual }, // PublicDocuments
    Folder { id: guid("3EB685DB-65F9-4CF6-A03A-E3EF65729F3D"), numbers: &[0x1A], base: Roaming, path: "", is: Usual }, // RoamingAppData
    Folder { id: guid("F1B32785-6FBA-4FCF-9D55-7B8E7F157091"), numbers: &[0x1C], base: Local, path: "", is: Usual }, // LocalAppData
    Folder { id: guid("A520A1A4-1780-4FF6-BD18-167343C5AF16"), numbers: &[], base: Profile, path: r"AppData\LocalLow", is: Usual }, // LocalAppDataLow
    Folder { id: guid("352481E8-33BE-4251-BA85-6007CAEDCF9D"), numbers: &[0x20], base: Local, path: r"Microsoft\Windows\INetCache", is: Usual }, // InternetCache
    Folder { id: guid("2B0F765D-C0E9-4171-908E-08A611B84FF6"), numbers: &[0x21], base: Local, path: r"Microsoft\Windows\INetCookies", is: Usual }, // Cookies
    Folder { id: guid("D9DC8A3B-B784-432E-A781-5A1130A75963"), numbers: &[0x22], base: Local, path: r"Microsoft\Windows\History", is: Usual }, // History
    Folder { id: guid("1AC14E77-02E7-4E5D-B744-2EB1AE5198B7"), numbers: &[0x25], base: Drive, path: r"Windows\System32", is: Fixed }, // System
    Folder { id: guid("D65231B0-B2F1-4857-A4CE-A8E7C6EA7D27"), numbers: &[0x29], base: Drive, path: r"Windows\SysWOW64", is: Fixed }, // SystemX86
    Folder { id: guid("F38BF404-1D43-42F2-9305-67DE0B28FC23"), numbers: &[0x24], base: Drive, path: "Windows", is: Fixed }, // Windows
    Folder { id: guid("5E6C858F-0E22-4760-9AFE-EA3317B67173"), numbers: &[0x28], base: Profile, path: "", is: Usual }, // Profile
    Folder { id: guid("33E28130-4E1E-4676-835A-98395C3BC3BB"), numbers: &[0x27], base: Profile, path: "Pictures", is: Usual }, // Pictures
    Folder { id: guid("7C5A40EF-A0FB-4BFC-874A-C0F2E0B9FA8E"), numbers: &[0x2A], base: Drive, path: "Program Files (x86)", is: Fixed }, // ProgramFilesX86
    Folder { id: guid("DE974D24-D9C6-4D3E-BF91-F4455120B917"), numbers: &[0x2C], base: Drive, path: r"Program Files (x86)\Common Files", is: Fixed }, // ProgramFilesCommonX86
    Folder { id: guid("6D809377-6AF0-444B-8957-A3773F02200E"), numbers: &[], base: Drive, path: "Program Files", is: Usual }, // ProgramFilesX64
    Folder { id: guid("6365D5A7-0F0D-45E5-87F6-0DA56B6A4F7D"), numbers: &[], base: Drive, path: r"Program Files\Common Files", is: Usual }, // ProgramFilesCommonX64
    Folder { id: guid("905E63B6-C1BF-494E-B29C-65B732D3D21A"), numbers: &[0x26], base: Drive, path: "Program Files", is: Usual }, // ProgramFiles
    Folder { id: guid("F7F1ED05-9F6D-47A2-AAAE-29D317C6F066"), numbers: &[0x2B], base: Drive, path: r"Program Files\Common Files", is: Usual }, // ProgramFilesCommon
    Folder { id: guid("5CD7AEE2-2219-4A67-B85D-6C9CE15660CB"), numbers: &[], base: Local, path: "Programs", is: Usual }, // UserProgramFiles
    Folder { id: guid("BCBD3057-CA5C-4622-B42D-BC56DB0AE516"), numbers: &[], base: Local, path: r"Programs\Common", is: Usual }, // UserProgramFilesCommon
    Folder { id: guid("724EF170-A42D-4FEF-9F26-B60E846FBA4F"), numbers: &[0x30], base: Roaming, path: r"Microsoft\Windows\Start Menu\Programs\Administrative Tools", is: Usual }, // AdminTools
    Folder { id: guid("D0384E7D-BAC3-4797-8F14-CBA229B392B5"), numbers: &[0x2F], base: ProgramData, path: r"Microsoft\Windows\Start Menu\Programs\Administrative Tools", is: Usual }, // CommonAdminTools
    Folder { id: guid("4BD8D571-6D19-48D3-BE97-422220080E43"), numbers: &[0x0D], base: Profile, path: "Music", is: Usual }, // Music
    Folder { id: guid("18989B1D-99B5-455B-841C-AB7C74E4DDFC"), numbers: &[0x0E], base: Profile, path: "Videos", is: Usual }, // Videos
    Folder { id: guid("C870044B-F49E-4126-A9C3-B52A1FF411E8"), numbers: &[], base: Local, path: r"Microsoft\Windows\Ringtones", is: Usual }, // Ringtones
    Folder { id: guid("B6EBFB86-6907-413C-9AF7-4FC2ABF07CC5"), numbers: &[0x36], base: Public, path: "Pictures", is: Usual }, // PublicPictures
    Folder { id: guid("3214FAB5-9757-4298-BB61-92A9DEAA44FF"), numbers: &[0x35], base: Public, path: "Music", is: Usual }, // PublicMusic
    Folder { id: guid("2400183A-6185-49FB-A2D8-4A392A602BA3"), numbers: &[0x37], base: Public, path: "Videos", is: Usual }, // PublicVideos
    Folder { id: guid("E555AB60-153B-4D17-9F04-A5FE99FC15EC"), numbers: &[], base: ProgramData, path: r"Microsoft\Windows\Ringtones", is: Usual }, // PublicRingtones
    Folder { id: guid("8AD10C31-2ADB-4296-A8F7-E4701232C972"), numbers: &[0x38], base: Drive, path: r"Windows\resources", is: Fixed }, // ResourceDir
    Folder { id: guid("2A00375E-224C-49DE-B8D1-440DF7EF3DDC"), numbers: &[0x39], base: Drive, path: r"Windows\resources\0409", is: Asked }, // LocalizedResourcesDir
    Folder { id: guid("C1BAE2D0-10DF-4334-BEDD-7AA20B227A9D"), numbers: &[0x3A], base: ProgramData, path: "OEM Links", is: Asked }, // CommonOEMLinks
    Folder { id: guid("9E52AB10-F80D-49DF-ACB8-4330F5687855"), numbers: &[0x3B], base: Local, path: r"Microsoft\Windows\Burn\Burn", is: Usual }, // CDBurning
    Folder { id: guid("0762D272-C50A-4BB0-A382-697DCD729B80"), numbers: &[], base: Drive, path: "Users", is: Usual }, // UserProfiles
    Folder { id: guid("DE92C1C7-837F-4F69-A3BB-86E631204A23"), numbers: &[], base: Profile, path: r"Music\Playlists", is: Asked }, // Playlists
    Folder { id: guid("B250C668-F57D-4EE1-A63C-290EE7D1AA1F"), numbers: &[], base: Public, path: r"Music\Sample Music", is: Asked }, // SampleMusic
    Folder { id: guid("C4900540-2379-4C75-844B-64E6FAF8716B"), numbers: &[], base: Public, path: r"Pictures\Sample Pictures", is: Asked }, // SamplePictures
    Folder { id: guid("859EAD94-2E85-48AD-A71A-0969CB56A6CD"), numbers: &[], base: Public, path: r"Videos\Sample Videos", is: Asked }, // SampleVideos
    Folder { id: guid("69D2CF90-FC33-4FB7-9A0C-EBB0F0FCB43C"), numbers: &[], base: Profile, path: r"Pictures\Slide Shows", is: Asked }, // PhotoAlbums
    Folder { id: guid("DFDF76A2-C82A-4D63-906A-5644AC457385"), numbers: &[], base: Public, path: "", is: Usual }, // Public
    Folder { id: guid("DF7266AC-9274-4867-8D55-3BD661DE872D"), numbers: &[], base: Drive, path: "", is: Virtual }, // ChangeRemovePrograms
    Folder { id: guid("A305CE99-F527-492B-8B1A-7E76FA98D6E4"), numbers: &[], base: Drive, path: "", is: Virtual }, // AppUpdates
    Folder { id: guid("DE61D971-5EBC-4F02-A3A9-6C82895E5C04"), numbers: &[], base: Drive, path: "", is: Virtual }, // AddNewPrograms
    Folder { id: guid("374DE290-123F-4565-9164-39C4925E467B"), numbers: &[], base: Profile, path: "Downloads", is: Usual }, // Downloads
    Folder { id: guid("3D644C9B-1FB8-4F30-9B45-F670235F79C0"), numbers: &[], base: Public, path: "Downloads", is: Usual }, // PublicDownloads
    Folder { id: guid("7D1D3A04-DEBB-4115-95CF-2F29DA2920DA"), numbers: &[], base: Profile, path: "Searches", is: Usual }, // SavedSearches
    Folder { id: guid("52A4F021-7B75-48A9-9F6B-4B87A210BC8F"), numbers: &[], base: Roaming, path: r"Microsoft\Internet Explorer\Quick Launch", is: Usual }, // QuickLaunch
    Folder { id: guid("56784854-C6CB-462B-8169-88E350ACB882"), numbers: &[], base: Profile, path: "Contacts", is: Usual }, // Contacts
    Folder { id: guid("DEBF2536-E1A8-4C59-B6A2-414586476AEA"), numbers: &[], base: ProgramData, path: r"Microsoft\Windows\GameExplorer", is: Usual }, // PublicGameTasks
    Folder { id: guid("054FAE61-4DD8-4787-80B6-090220C4B700"), numbers: &[], base: Local, path: r"Microsoft\Windows\GameExplorer", is: Usual }, // GameTasks
    Folder { id: guid("4C5C32FF-BB9D-43B0-B5B4-2D72E54EAAA4"), numbers: &[], base: Profile, path: "Saved Games", is: Usual }, // SavedGames
    Folder { id: guid("98EC0E18-2098-4D44-8644-66979315A281"), numbers: &[], base: Drive, path: "", is: Virtual }, // SEARCH_MAPI
    Folder { id: guid("EE32E446-31CA-4ABA-814F-A5EBD2FD6D5E"), numbers: &[], base: Drive, path: "", is: Virtual }, // SEARCH_CSC
    Folder { id: guid("BFB9D5E0-C6A9-404C-B2B2-AE6DB6AF4968"), numbers: &[], base: Profile, path: "Links", is: Usual }, // Links
    Folder { id: guid("F3CE0F7C-4901-4ACC-8648-D5D44B04EF8F"), numbers: &[], base: Drive, path: "", is: Virtual }, // UsersFiles
    Folder { id: guid("A302545D-DEFF-464B-ABE8-61C8648D939B"), numbers: &[], base: Drive, path: "", is: Virtual }, // UsersLibraries
    Folder { id: guid("190337D1-B8CA-4121-A639-6D472D16972A"), numbers: &[], base: Drive, path: "", is: Virtual }, // SearchHome
    Folder { id: guid("1B3EA5DC-B587-4786-B4EF-BD1DC332AEAE"), numbers: &[], base: Roaming, path: r"Microsoft\Windows\Libraries", is: Usual }, // Libraries
    Folder { id: guid("48DAF80B-E6CF-4F4E-B800-0E69D84EE384"), numbers: &[], base: Public, path: "Libraries", is: Usual }, // PublicLibraries
    Folder { id: guid("1E87508D-89C2-42F0-8A7E-645A0F50CA58"), numbers: &[], base: Drive, path: "", is: Virtual }, // AppsFolder
    Folder { id: guid("B7BEDE81-DF94-4682-A7D8-57A52620B86F"), numbers: &[], base: Profile, path: r"Pictures\Screenshots", is: Usual }, // Screenshots
    Folder { id: guid("AB5FB87B-7CE2-4F83-915D-550846C9537B"), numbers: &[], base: Profile, path: r"Pictures\Camera Roll", is: Asked }, // CameraRoll
    Folder { id: guid("3B193882-D3AD-4EAB-965A-69829D1FB59F"), numbers: &[], base: Profile, path: r"Pictures\Saved Pictures", is: Asked }, // SavedPictures
    Folder { id: guid("1C2AC1DC-4358-4B6C-9733-AF21156576F0"), numbers: &[], base: Drive, path: "", is: Virtual }, // Device
    Folder { id: guid("31C0DD25-9439-4F12-BF41-7FF4EDA38722"), numbers: &[], base: Profile, path: "3D Objects", is: Asked }, // Objects3D
    Folder { id: guid("EDC0FE71-98D8-4F4A-B920-C8DC133CB165"), numbers: &[], base: Profile, path: r"Videos\Captures", is: Usual }, // AppCaptures
    Folder { id: guid("F42EE2D3-909F-4907-8871-4C22FC0BF756"), numbers: &[], base: Profile, path: "Documents", is: Usual }, // LocalDocuments
    Folder { id: guid("0DDD015D-B06C-45D5-8C4C-F59713854639"), numbers: &[], base: Profile, path: "Pictures", is: Usual }, // LocalPictures
    Folder { id: guid("35286A68-3C57-41A1-BBB1-0EAE73D76C95"), numbers: &[], base: Profile, path: "Videos", is: Usual }, // LocalVideos
    Folder { id: guid("A0C69A99-21C8-4671-8703-7934162FCF1D"), numbers: &[], base: Profile, path: "Music", is: Usual }, // LocalMusic
    Folder { id: guid("7D83EE9B-2244-4E70-B1F5-5393042AF1E4"), numbers: &[], base: Profile, path: "Downloads", is: Usual }, // LocalDownloads
    Folder { id: guid("B2C5E279-7ADD-439F-B28C-C41FE1BBF672"), numbers: &[], base: Local, path: "Desktop", is: Asked }, // AppDataDesktop
    Folder { id: guid("7BE16610-1F7F-44AC-BFF0-83E15F2FFCA1"), numbers: &[], base: Local, path: "Documents", is: Asked }, // AppDataDocuments
    Folder { id: guid("7CFBEFBC-DE1F-45AA-B843-A542AC536CC9"), numbers: &[], base: Local, path: "Favorites", is: Asked }, // AppDataFavorites
    Folder { id: guid("559D40A3-A036-40FA-AF61-84CB430A4D34"), numbers: &[], base: Local, path: "ProgramData", is: Asked }, // AppDataProgramData
];
