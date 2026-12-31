use super::*;
use std::borrow::Cow;
pub(super) struct Assets;
impl AssetSource for Assets {
    fn load(&self, path: &str) -> gpui_kit::Result<Option<Cow<'static, [u8]>>> {
        let data: &[u8] = match path {
            "ArrowDown" => include_bytes!("../../assets/ArrowDown.svg"),
            "ArrowLeft" => include_bytes!("../../assets/ArrowLeft.svg"),
            "ArrowRight" => include_bytes!("../../assets/ArrowRight.svg"),
            "ArrowSquareOut" => include_bytes!("../../assets/ArrowSquareOut.svg"),
            "ArrowUp" => include_bytes!("../../assets/ArrowUp.svg"),
            "ArrowsClockwise" => include_bytes!("../../assets/ArrowsClockwise.svg"),
            "ArrowsOut" => include_bytes!("../../assets/ArrowsOut.svg"),
            "Broom" => include_bytes!("../../assets/Broom.svg"),
            "CaretDown" => include_bytes!("../../assets/CaretDown.svg"),
            "CaretRight" => include_bytes!("../../assets/CaretRight.svg"),
            "ChartPieSlice" => include_bytes!("../../assets/ChartPieSlice.svg"),
            "Check" => include_bytes!("../../assets/Check.svg"),
            "Compass" => include_bytes!("../../assets/Compass.svg"),
            "Copy" => include_bytes!("../../assets/Copy.svg"),
            "Crosshair" => include_bytes!("../../assets/Crosshair.svg"),
            "DoorOpen" => include_bytes!("../../assets/DoorOpen.svg"),
            "DotsSixVertical" => include_bytes!("../../assets/DotsSixVertical.svg"),
            "DotsThree" => include_bytes!("../../assets/DotsThree.svg"),
            "Eye" => include_bytes!("../../assets/Eye.svg"),
            "EyeSlash" => include_bytes!("../../assets/EyeSlash.svg"),
            "FolderOpen" => include_bytes!("../../assets/FolderOpen.svg"),
            "FolderPlus" => include_bytes!("../../assets/FolderPlus.svg"),
            "FolderSimple" => include_bytes!("../../assets/FolderSimple.svg"),
            "Globe" => include_bytes!("../../assets/Globe.svg"),
            "Info" => include_bytes!("../../assets/Info.svg"),
            "List" => include_bytes!("../../assets/List.svg"),
            "MagnifyingGlass" => include_bytes!("../../assets/MagnifyingGlass.svg"),
            "Minus" => include_bytes!("../../assets/Minus.svg"),
            "Monitor" => include_bytes!("../../assets/Monitor.svg"),
            "Path" => include_bytes!("../../assets/Path.svg"),
            "PencilSimple" => include_bytes!("../../assets/PencilSimple.svg"),
            "Play" => include_bytes!("../../assets/Play.svg"),
            "Plus" => include_bytes!("../../assets/Plus.svg"),
            "ShieldCheck" => include_bytes!("../../assets/ShieldCheck.svg"),
            "ShieldWarning" => include_bytes!("../../assets/ShieldWarning.svg"),
            "Signpost" => include_bytes!("../../assets/Signpost.svg"),
            "SquaresFour" => include_bytes!("../../assets/SquaresFour.svg"),
            "Stack" => include_bytes!("../../assets/Stack.svg"),
            "Trash" => include_bytes!("../../assets/Trash.svg"),
            "UserGear" => include_bytes!("../../assets/UserGear.svg"),
            "Warning" => include_bytes!("../../assets/Warning.svg"),
            "X" => include_bytes!("../../assets/X.svg"),
            "Paper" => include_bytes!("../../assets/Paper.svg"),
            "Gate" => include_bytes!("../../assets/Gate.svg"),
            _ => return gpui_kit::assets::Assets.load(path),
        };
        Ok(Some(Cow::Borrowed(data)))
    }
    fn list(&self, path: &str) -> gpui_kit::Result<Vec<SharedString>> {
        gpui_kit::assets::Assets.list(path)
    }
}
