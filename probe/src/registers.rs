//! The registers the probe reads of an Intel Xe-LP chip: identification,
//! memory, and all that decides a picture. A fixed list, each harmless to
//! read by Intel's manuals:
//!
//! * A display register whose power well is off reads as zero, and one that
//!   does not exist too (Rocket Lake volume 2, PWR_WELL_CTL; Tiger Lake
//!   volume 13, "SW Virtualization Reserved MMIO range"). So the list has
//!   the four pipes of the largest chip.
//! * A GT register whose domain sleeps or is fused off reads as zero (Tiger
//!   Lake volume 13, "Force-wake"), so the probe wakes GT and render first:
//!   the only two registers it writes, given back after it.
//! * Left out is what does something when read: every data port that moves
//!   its index on (gamma, scaler, 3D LUT, EDID), GMBUS, and the interrupt
//!   selectors. The south display's registers are in no public volume.
//!
//! Pages are those of Tiger Lake's volume 2c, parts 1 and 2; Rocket Lake's
//! volume 2 has the same registers where it lists them.

/// The chips the list is for: Rocket Lake's, and the UHD 770 of Alder and
/// Raptor Lake, whose graphics and display are of the same generation.
pub const DEVICES: &[u16] = &[0x4C8A, 0x4C8B, 0x4C90, 0x4C9A, 0x4680, 0xA780];

/// Pairs of a wake request and its answer (Tiger Lake volume 13 p. 7). A
/// request's upper half says which bits of the lower are written.
pub const WAKES: [(u32, u32); 2] = [(0xA188, 0x13_0044), (0xA278, 0x0D84)];

/// End of the registers behind BAR 0; the global table follows.
pub const END: u32 = 0x20_0000;

pub struct Group {
    pub what: &'static str,
    /// Needs [`WAKES`].
    pub sleeps: bool,
    /// How many copies there are and how far apart, twice: pipes and what
    /// each of them has several of.
    pub copies: [(u32, u32); 2],
    pub registers: &'static [(u32, &'static str)],
}

const fn once(what: &'static str, registers: &'static [(u32, &'static str)]) -> Group {
    Group { what, sleeps: false, copies: [(1, 0), (1, 0)], registers }
}

pub const GROUPS: &[Group] = &[
    // Part 1 p. 218-222, 364, 430, 440, 824, 988, 1018, 1048; part 2 p. 1062-1070.
    once("chip and power", &[
        (0x4_2000, "FUSE_STATUS"),
        (0x5_1000, "DFSM"),
        (0x5_1004, "DSSM"),
        (0x4_2400, "DE_POWER1"),
        (0x4_2404, "DE_POWER2"),
        (0x4_5400, "PWR_WELL_CTL1"),
        (0x4_5404, "PWR_WELL_CTL2"),
        (0x4_5440, "PWR_WELL_CTL_AUX1"),
        (0x4_5444, "PWR_WELL_CTL_AUX2"),
        (0x4_5450, "PWR_WELL_CTL_DDI1"),
        (0x4_5454, "PWR_WELL_CTL_DDI2"),
        (0x4_5504, "DC_STATE_EN"),
        (0x4_6408, "NDE_RSTWRN_OPT"),
        (0x4_6440, "DCPR_STATUS_1"),
        (0x10_8040, "GGC"),
        (0x10_80C0, "DSMBASE"),
        (0x10_8100, "GSMBASE"),
    ]),
    // Part 1 p. 360, 414-440, 1038, 1076-1078, 1234.
    once("interrupts", &[
        (0x19_0010, "GFX_MSTR_INTR"),
        (0x19_0030, "RENDER_COPY_INTR_ENABLE"),
        (0x19_0090, "RCS0_RSVD_INTR_MASK"),
        (0x19_00A0, "BCS_RSVD_INTR_MASK"),
        (0x4_4200, "DISPLAY_INT_CTL"),
        (0x4_4440, "DE_PORT_INTERRUPT"),
        (0x4_4460, "DE_MISC_INTERRUPT"),
        (0x4_4470, "DE_HPD_INTERRUPT"),
        (0x4_4030, "TBT_HOTPLUG_CTL"),
        (0x4_4038, "TC_HOTPLUG_CTL"),
    ]),
    // Part 1 p. 218-222, 354, 606, 648-656; part 2 p. 1336.
    once("clocks", &[
        (0x4_6000, "CDCLK_CTL"),
        (0x4_6070, "CDCLK_PLL_ENABLE"),
        (0x4_6010, "DPLL0_ENABLE"),
        (0x4_6014, "DPLL1_ENABLE"),
        (0x4_6018, "DPLL4_ENABLE"),
        (0x4_6020, "TBT_PLL_ENABLE"),
        (0x4_6030, "MGPLL1_ENABLE"),
        (0x4_6034, "MGPLL2_ENABLE"),
        (0x4_610C, "DDI_CLK_SEL_USBC1"),
        (0x4_6110, "DDI_CLK_SEL_USBC2"),
        (0x4_6140, "TRANS_CLK_SEL_A"),
        (0x4_6144, "TRANS_CLK_SEL_B"),
        (0x4_6148, "TRANS_CLK_SEL_C"),
        (0x4_614C, "TRANS_CLK_SEL_D"),
        (0x16_4280, "DPCLKA_CFGCR0"),
        (0x16_4284, "DPLL0_CFGCR0"),
        (0x16_4288, "DPLL0_CFGCR1"),
        (0x16_428C, "DPLL1_CFGCR0"),
        (0x16_4290, "DPLL1_CFGCR1"),
        (0x16_4294, "DPLL4_CFGCR0"),
        (0x16_4298, "DPLL4_CFGCR1"),
        (0x16_4B00, "DPLL0_DIV0"),
        (0x16_4C00, "DPLL1_DIV0"),
        (0x16_4E00, "DPLL4_DIV0"),
        (0x16_4B10, "DPLL0_SSC"),
        (0x16_4C10, "DPLL1_SSC"),
        (0x16_4E10, "DPLL4_SSC"),
    ]),
    // Part 1 p. 50-52, 330-334, 906; part 2 p. 6-12, 1690.
    once("display buffer", &[
        (0x4_5000, "ARB_CTL"),
        (0x4_5004, "ARB_CTL2"),
        (0x4_5008, "DBUF_CTL_S1"),
        (0x4_4FE8, "DBUF_CTL_S2"),
        (0x4_500C, "DBUF_STATUS_S1"),
        (0x4_4FEC, "DBUF_STATUS_S2"),
        (0x4_5038, "MBUS_ABOX_CTL"),
        (0x4_503C, "MBUS_UBOX_CTL"),
        (0x4_5040, "MBUS_BBOX_CTL_S1"),
        (0x4_5044, "MBUS_BBOX_CTL_S2"),
        (0x4_5048, "MBUS_ABOX1_CTL"),
        (0x4_504C, "MBUS_ABOX2_CTL"),
        (0x4_5270, "WM_LINETIME_A"),
        (0x4_5274, "WM_LINETIME_B"),
        (0x4_5278, "WM_LINETIME_C"),
        (0x4_527C, "WM_LINETIME_D"),
        (0x4_3200, "FBC_CFB_BASE_A"),
        (0x4_3208, "FBC_CTL_A"),
    ]),
    // Part 1 p. 162-164, 340-352; part 2 p. 662, 884, 894-902, 1446; Rocket
    // Lake p. 132. The outputs' own circuits: what has to be read before
    // they are set up (Tiger Lake volume 12, "Combo PHY Initialization").
    once("outputs", &[
        (0x6_4000, "DDI_BUF_CTL_A"),
        (0x6_4100, "DDI_BUF_CTL_B"),
        (0x6_4200, "DDI_BUF_CTL_C"),
        (0x6_4300, "DDI_BUF_CTL_USBC1"),
        (0x6_4400, "DDI_BUF_CTL_USBC2"),
        (0x6_4010, "DDI_AUX_CTL_A"),
        (0x6_4110, "DDI_AUX_CTL_B"),
        (0x6_4210, "DDI_AUX_CTL_C"),
        (0x6_4310, "DDI_AUX_CTL_USBC1"),
        (0x6_4410, "DDI_AUX_CTL_USBC2"),
        (0x4_5050, "HDPORT_STATE"),
        (0x6_4C00, "PHY_MISC_A"),
        (0x6_4C04, "PHY_MISC_B"),
        (0x6_4C08, "PHY_MISC_C"),
        (0x16_2014, "PORT_CL_DW5_A"),
        (0x6_C014, "PORT_CL_DW5_B"),
        (0x16_0014, "PORT_CL_DW5_C"),
        (0x16_2100, "PORT_COMP_DW0_A"),
        (0x6_C100, "PORT_COMP_DW0_B"),
        (0x16_0100, "PORT_COMP_DW0_C"),
        (0x16_210C, "PORT_COMP_DW3_A"),
        (0x6_C10C, "PORT_COMP_DW3_B"),
        (0x16_010C, "PORT_COMP_DW3_C"),
        (0x4_8250, "BLC_PWM_CTL"),
        (0x4_8254, "BLC_PWM_DATA"),
        (0x4_8400, "UTIL_PIN_CTL"),
    ]),
    // Part 1 p. 326-328, 598-602, 1284; part 2 p. 702, 1236-1242, 1338-1394.
    Group { what: "transcoders", sleeps: false, copies: [(4, 0x1000), (1, 0)], registers: &[
        (0x6_0000, "TRANS_HTOTAL"),
        (0x6_0004, "TRANS_HBLANK"),
        (0x6_0008, "TRANS_HSYNC"),
        (0x6_000C, "TRANS_VTOTAL"),
        (0x6_0010, "TRANS_VBLANK"),
        (0x6_0014, "TRANS_VSYNC"),
        (0x6_001C, "PIPE_SRCSZ"),
        (0x6_0028, "TRANS_VSYNCSHIFT"),
        (0x6_0030, "TRANS_DATAM1"),
        (0x6_0034, "TRANS_DATAN1"),
        (0x6_0040, "TRANS_LINKM1"),
        (0x6_0044, "TRANS_LINKN1"),
        (0x6_0400, "TRANS_DDI_FUNC_CTL"),
        (0x6_0404, "TRANS_DDI_FUNC_CTL2"),
        (0x6_0410, "TRANS_MSA_MISC"),
        (0x6_0420, "TRANS_VRR_CTL"),
        (0x6_0540, "DP_TP_CTL"),
        (0x6_0544, "DP_TP_STATUS"),
        (0x6_0800, "SRD_CTL"),
        (0x6_0840, "SRD_STATUS"),
        (0x7_0008, "TRANS_CONF"),
    ] },
    // Part 1 p. 302-324; part 2 p. 10, 668-716, 848.
    Group { what: "pipes", sleeps: false, copies: [(4, 0x1000), (1, 0)], registers: &[
        (0x7_0000, "PIPE_SCANLINE"),
        (0x7_0028, "PIPE_ARB_CTL"),
        (0x7_002C, "PIPE_MISC2"),
        (0x7_0030, "PIPE_MISC"),
        (0x7_0034, "PIPE_BOTTOM_COLOR"),
        (0x7_003C, "PIPE_MBUS_DBOX_CTL"),
        (0x7_0040, "PIPE_FRMCNT"),
        (0x7_0044, "PIPE_FLIPCNT"),
        (0x7_0048, "PIPE_FRMTMSTMP"),
        (0x7_004C, "PIPE_FLIPTMSTMP"),
        (0x7_0058, "PIPE_STATUS"),
        (0x7_0080, "CUR_CTL"),
        (0x7_0084, "CUR_BASE"),
        (0x7_0088, "CUR_POS"),
        (0x7_00AC, "CUR_SURFLIVE"),
        (0x7_0140, "CUR_WM_0"),
        (0x7_0168, "CUR_WM_TRANS"),
        (0x7_017C, "CUR_BUF_CFG"),
    ] },
    Group { what: "pipe interrupts", sleeps: false, copies: [(4, 0x10), (1, 0)], registers: &[
        (0x4_4400, "DE_PIPE_INTERRUPT ISR"),
        (0x4_4404, "DE_PIPE_INTERRUPT IMR"),
        (0x4_4408, "DE_PIPE_INTERRUPT IIR"),
        (0x4_440C, "DE_PIPE_INTERRUPT IER"),
    ] },
    // Part 1 p. 288, 1002.
    Group { what: "gamma", sleeps: false, copies: [(4, 0x800), (1, 0)], registers: &[(0x4_A480, "GAMMA_MODE")] },
    Group { what: "colour matrix", sleeps: false, copies: [(4, 0x100), (1, 0)], registers: &[(0x4_9028, "CSC_MODE")] },
    // Part 2 p. 990-1016.
    Group { what: "scalers", sleeps: false, copies: [(4, 0x800), (2, 0x100)], registers: &[
        (0x6_8160, "PS_PWR_GATE"),
        (0x6_8170, "PS_WIN_POS"),
        (0x6_8174, "PS_WIN_SZ"),
        (0x6_8180, "PS_CTRL"),
    ] },
    // Part 2 p. 716-868. The firmware's picture is on the first plane.
    Group { what: "first planes", sleeps: false, copies: [(4, 0x1000), (1, 0)], registers: &[
        (0x7_0180, "PLANE_CTL_1"),
        (0x7_0188, "PLANE_STRIDE_1"),
        (0x7_018C, "PLANE_POS_1"),
        (0x7_0190, "PLANE_SIZE_1"),
        (0x7_019C, "PLANE_SURF_1"),
        (0x7_01A4, "PLANE_OFFSET_1"),
        (0x7_01AC, "PLANE_SURFLIVE_1"),
        (0x7_01CC, "PLANE_COLOR_CTL_1"),
        (0x7_0240, "PLANE_WM_0_1"),
        (0x7_0244, "PLANE_WM_1_1"),
        (0x7_0268, "PLANE_WM_TRANS_1"),
        (0x7_027C, "PLANE_BUF_CFG_1"),
    ] },
    Group { what: "other planes", sleeps: false, copies: [(4, 0x1000), (4, 0x100)], registers: &[
        (0x7_0280, "PLANE_CTL"),
        (0x7_037C, "PLANE_BUF_CFG"),
    ] },
    // Part 1 p. 242-250, 1264; part 2 p. 76-96, 108, 114, 1322.
    Group { what: "graphics engine", sleeps: true, copies: [(1, 0), (1, 0)], registers: &[
        (0x0D00, "CONFIG0"),
        (0x0D04, "CONFIG1"),
        (0x9094, "MGGC"),
        (0x90D0, "DSMBASE LSB"),
        (0x90D4, "DSMBASE MSB"),
        (0x90D8, "GSMBASE LSB"),
        (0x90DC, "GSMBASE MSB"),
        (0x9118, "FUSE3"),
        (0x911C, "FUSE1"),
        (0x9134, "MIRROR_EU_DISABLE0"),
        (0x9138, "MIRROR_GT_SLICE_EN"),
        (0x913C, "MIRROR_GT_DSS_ENABLE"),
        (0x941C, "GDRST"),
        (0x9420, "Misc Reset Control"),
        (0x9424, "MISCCPCTL"),
        (0x21A8, "Context Sizes"),
        (0xB134, "L3ALLOCREG"),
        (0xB138, "TCCNTLREG"),
    ] },
];

impl Group {
    /// Every register of the group, copy by copy.
    pub fn all(&self) -> impl Iterator<Item = (u32, &'static str)> {
        let [(many, far), (few, near)] = self.copies;
        let registers = self.registers;
        (0..many * few).flat_map(move |i| {
            let by = i / few * far + i % few * near;
            registers.iter().map(move |&(register, name)| (register + by, name))
        })
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use std::collections::BTreeSet;

    #[test]
    fn every_register_is_named_once() {
        let all: std::vec::Vec<u32> = GROUPS.iter().flat_map(Group::all).map(|(r, _)| r).collect();
        assert_eq!(all.iter().collect::<BTreeSet<_>>().len(), all.len());
        assert!(all.iter().all(|r| r % 4 == 0 && *r < END));
        assert!(all.len() < 512, "{} registers are too many pages", all.len());
    }

    /// The data ports that move on when read, by the manual.
    #[test]
    fn nothing_that_moves_on_is_read() {
        let bad = |r: u32| {
            let pipe = r & !0x1800;
            matches!(pipe, 0x4_A404 | 0x4_A40C | 0x4_A484 | 0x4_A488 | 0x4_A004)
                || matches!(r & 0x7FF, 0x19C | 0x1A4 | 0x29C | 0x2A4) && (0x6_8000..0x6_A000).contains(&r)
                || (0xC_0000..0x10_0000).contains(&r)
                || matches!(r, 0x19_0060 | 0x19_0064 | 0x19_0018 | 0x19_001C)
        };
        for (r, name) in GROUPS.iter().flat_map(Group::all) {
            assert!(!bad(r), "{r:X} {name}");
        }
    }

    #[test]
    fn copies_lie_where_the_manual_has_them() {
        let name = |at| GROUPS.iter().flat_map(Group::all).find(|(r, _)| *r == at).map(|(_, n)| n);
        assert_eq!(name(0x7_3280), Some("PLANE_CTL"));
        assert_eq!(name(0x7_267C), Some("PLANE_BUF_CFG"));
        assert_eq!(name(0x6_9A80), Some("PS_CTRL"));
        assert_eq!(name(0x6_3014), Some("TRANS_VSYNC"));
        assert_eq!(name(0x4_4438), Some("DE_PIPE_INTERRUPT IIR"));
    }
}
