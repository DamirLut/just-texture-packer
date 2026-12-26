//! The window, described once in Raven XML; `app` finds the widgets by name.

/// The key the shortcuts of the platform are made with: Raven takes "Ctrl" as the
/// Control key on every platform.
const PRIMARY: &str = if cfg!(target_os = "macos") {
    "Cmd"
} else {
    "Ctrl"
};

pub fn window_xml() -> String {
    WINDOW_XML.replace("{primary}", PRIMARY)
}

const WINDOW_XML: &str = r#"
<Window Title="just-texture-packer" Width="1360" Height="840" MinWidth="940" MinHeight="600" Remember="main">
    <Shortcut Keys="{primary}+O" Action="workspace.open"/>
    <Shortcut Keys="{primary}+S" Action="config.save"/>
    <Shortcut Keys="{primary}+Enter" Action="pack.run"/>

    <VBox>
        <HBox Name="toolbar" Spacing="8" Slot.Padding="10,8">
            <Button Text="Open folder…" Style="Flat" OnClicked="workspace.open" Tooltip="Open a folder as the workspace ({primary}+O)"/>
            <Label Name="workspace.label" Text="No folder open" Slot.VAlign="Center" Opacity="0.8"/>
            <Spacer Slot.Fill="1"/>
            <Button Name="inputs.add" Text="Add folder…" Style="Flat" OnClicked="inputs.add" Tooltip="Pack another folder or file next to the open one"/>
            <Button Name="config.save" Text="Save config" Style="Flat" OnClicked="config.save" Tooltip="Write the config file ({primary}+S)"/>
            <Button Name="pack.run" Text="Pack" Style="Primary" MinWidth="84" OnClicked="pack.run" Tooltip="Write the atlas and the manifests ({primary}+Enter)"/>
        </HBox>
        <Separator/>

        <Switcher Name="views" Slot.Fill="1" Index="0">
            <VBox Name="welcome" Spacing="10" Slot.HAlign="Center" Slot.VAlign="Center">
                <Label Text="Open a folder to preview its texture atlas" TextSize="20" TextAlign="Center"/>
                <Label Text="or drop a folder or image files anywhere in this window" Opacity="0.6" TextAlign="Center"/>
                <Button Text="Choose folder…" Style="Primary" OnClicked="workspace.open" Slot.HAlign="Center" Slot.Padding="0,8,0,0" MinWidth="160"/>
            </VBox>

            <Splitter Name="panes" MinPaneSize="220">
                <VBox Spacing="6" Slot.Padding="8,8,4,8" Slot.Fill="1.7">
                    <Label Text="Sources" Opacity="0.7"/>
                    <TreeView Name="tree" Slot.Fill="1"/>
                </VBox>
                <VBox Spacing="6" Slot.Padding="8,8,4,8" Slot.Fill="4.6">
                    <HBox Name="preview.bar" Spacing="6">
                        <Button Name="page.prev" Text="‹" Style="Flat" OnClicked="page.prev" Tooltip="Previous page" MinWidth="30"/>
                        <Label Name="page.label" Text="1 / 1" Slot.VAlign="Center" Opacity="0.8"/>
                        <Button Name="page.next" Text="›" Style="Flat" OnClicked="page.next" Tooltip="Next page" MinWidth="30"/>
                        <Label Name="page.file" Slot.VAlign="Center" Slot.Fill="1" Opacity="0.8"/>
                        <Checkbox Name="frames.show" Text="Frames" Checked="true" OnChanged="preview.frames" Tooltip="Outline every sprite on the page" Slot.VAlign="Center"/>
                        <Button Name="zoom.out" Text="−" Style="Flat" OnClicked="preview.zoom_out" Tooltip="Zoom out" MinWidth="30"/>
                        <Label Name="zoom.label" Text="100%" Slot.VAlign="Center" MinWidth="46" TextAlign="Center"/>
                        <Button Name="zoom.in" Text="+" Style="Flat" OnClicked="preview.zoom_in" Tooltip="Zoom in" MinWidth="30"/>
                        <Button Name="zoom.fit" Text="Fit" Style="Flat" OnClicked="preview.fit" Tooltip="Fit the page in the view (double click)"/>
                    </HBox>
                    <Custom Name="preview" Slot.Fill="1" Cursor="Crosshair"/>
                </VBox>
                <ScrollBox Name="config.scroll" Slot.Fill="2.9">
                    <VBox Name="config.form" Spacing="14" Slot.Padding="10"/>
                </ScrollBox>
            </Splitter>
        </Switcher>

        <HBox Name="statusbar" Spacing="10" Slot.Padding="10,6">
            <Label Name="status.kind" Slot.VAlign="Center" Opacity="0.6"/>
            <Label Name="status.message" Slot.VAlign="Center" Slot.Fill="1"/>
            <Label Name="status.details" Slot.VAlign="Center" Opacity="0.55"/>
        </HBox>
    </VBox>
</Window>"#;
