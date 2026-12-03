// Create independent STEP cases for the production geometry worker.
#include <BRepAlgoAPI_Cut.hxx>
#include <BRepAlgoAPI_Fuse.hxx>
#include <BRepBuilderAPI_Transform.hxx>
#include <BRep_Builder.hxx>
#include <BRepCheck_Analyzer.hxx>
#include <BRepPrimAPI_MakeBox.hxx>
#include <BRepPrimAPI_MakeCylinder.hxx>
#include <Interface_Static.hxx>
#include <STEPControl_Writer.hxx>
#include <TopExp_Explorer.hxx>
#include <TopoDS_Compound.hxx>
#include <gp_Dir.hxx>
#include <gp_Pnt.hxx>
#include <gp_Trsf.hxx>
#include <gp_Vec.hxx>

#include <filesystem>
#include <iostream>
#include <initializer_list>
#include <stdexcept>
#include <string>

namespace {
namespace fs = std::filesystem;

void require(bool condition, const char* message) {
    if (!condition) {
        throw std::runtime_error(message);
    }
}

void write(const fs::path& path, const TopoDS_Shape& shape, const char* units = "MM") {
    require(!shape.IsNull() && BRepCheck_Analyzer(shape).IsValid(), "Invalid fixture BRep");
    STEPControl_Writer writer;
    require(Interface_Static::SetCVal("write.step.unit", units), "Unsupported fixture STEP units");
    require(writer.Transfer(shape, STEPControl_AsIs) == IFSelect_RetDone,
            "Could not transfer fixture BRep to STEP");
    require(writer.Write(path.string().c_str()) == IFSelect_RetDone, "Could not write fixture STEP");
}

TopoDS_Shape cylinder(double x, double y, double z, double radius, double depth) {
    return BRepPrimAPI_MakeCylinder(gp_Ax2(gp_Pnt(x, y, z), gp_Dir(0., 0., 1.)), radius, depth).Shape();
}

TopoDS_Shape plate(double z, double depth, double radius) {
    TopoDS_Shape shape = BRepPrimAPI_MakeBox(gp_Pnt(-20., -12., z), 40., 24., depth).Shape();
    for (double x : {-12., 12.}) {
        BRepAlgoAPI_Cut cut(shape, cylinder(x, 0., z - 1., radius, depth + 2.));
        require(cut.IsDone(), "Failed to cut fixture bore");
        shape = cut.Shape();
    }
    return shape;
}

TopoDS_Shape screw(double x, double z, double radius) {
    BRepAlgoAPI_Fuse fuse(cylinder(x, 0., z - 4.5, radius, 12.5),
                         cylinder(x, 0., z + 8., 2.75, 2.));
    require(fuse.IsDone(), "Failed to unite fixture screw and head");
    return fuse.Shape();
}

TopoDS_Compound compound(std::initializer_list<TopoDS_Shape> members) {
    BRep_Builder builder;
    TopoDS_Compound result;
    builder.MakeCompound(result);
    for (const auto& member : members) {
        builder.Add(result, member);
    }
    return result;
}

void fixtures(const fs::path& root) {
    fs::create_directories(root);
    const auto stock = BRepPrimAPI_MakeBox(gp_Pnt(-30., -15., -6.), 60., 30., 12.).Shape();
    for (bool full_width : {false, true}) {
        const double x = full_width ? -35. : -5.;
        const double width = full_width ? 70. : 10.;
        const auto notch = BRepPrimAPI_MakeBox(gp_Pnt(x, -17., 3.), width, 5., 6.).Shape();
        BRepAlgoAPI_Cut cut(stock, notch);
        require(cut.IsDone() && !cut.HasErrors(), "Failed to cut stock edge fixture");
        write(root / (full_width ? "stock-edge-missing.step" : "stock-edge-split.step"), cut.Shape());
    }
    write(root / "camera.step", plate(0., 8., 1.65));
    write(root / "bracket.step", plate(-5., 5., 1.50));
    const auto open_face = TopExp_Explorer(plate(-5., 5., 1.50), TopAbs_FACE).Current();
    write(root / "open-face.step", open_face);
    write(root / "gap.step", plate(-5.25, 5., 1.50));
    write(root / "undersized.step", plate(-5., 5., 1.40));
    write(root / "left.step", screw(-12., 0., 1.48));
    write(root / "right.step", screw(12., 0., 1.48));
    write(root / "raised.step", screw(12., 0.50, 1.48));
    write(root / "unseated.step", screw(12., 14., 1.48));
    write(root / "loose.step", screw(12., 0., 1.05));
    write(root / "offset.step", screw(12.15, 0., 1.48));
    write(root / "boss.step", cylinder(12., 0., -4.5, 1.48, 12.5));
    write(root / "bracket-inch.step", plate(-5., 5., 1.50), "INCH");
    write(root / "camera-with-screws.step",
          compound({plate(0., 8., 1.65), screw(-12., 0., 1.48), screw(12., 0., 1.48)}));
    write(root / "bracket-with-screws.step",
          compound({plate(-5., 5., 1.50), screw(-12., 0., 1.48), screw(12., 0., 1.48)}));
    write(root / "camera-with-raised-screw.step",
          compound({plate(0., 8., 1.65), screw(-12., 0., 1.48), screw(12., 0.50, 1.48)}));
    write(root / "camera-with-duplicate-screw.step",
          compound({plate(0., 8., 1.65), screw(-12., 0., 1.48), screw(-12., 0., 1.48)}));

    gp_Trsf pose;
    pose.SetRotation(gp_Ax1(gp_Pnt(), gp_Dir(1., 2., 3.)), 0.8);
    pose.SetTranslationPart(gp_Vec(27., -43., 12.));
    const auto moved = [&](const TopoDS_Shape& shape) { return BRepBuilderAPI_Transform(shape, pose, true).Shape(); };
    write(root / "camera-rotated.step", moved(plate(0., 8., 1.65)));
    write(root / "bracket-rotated.step", moved(plate(-5., 5., 1.50)));
    write(root / "left-rotated.step", moved(screw(-12., 0., 1.48)));
    write(root / "right-rotated.step", moved(screw(12., 0., 1.48)));
    // Match the actual repository RealSense model's central bottom bore, separately
    // from the controlled two-screw assembly above. The observed axis is checked in Rust.
    const auto support = BRepPrimAPI_MakeBox(gp_Pnt(-5., -5., -16.5), 10., 10., 4.).Shape();
    BRepAlgoAPI_Cut through(support, cylinder(0., 0., -17.5, 3.18, 6.));
    require(through.IsDone(), "Failed to cut RealSense fixture bracket");
    write(root / "realsense-support.step", through.Shape());
    BRepAlgoAPI_Fuse fastener(cylinder(0., 0., -16.5, 2.95, 5.7),
                             cylinder(0., 0., -18.5, 4.50, 2.));
    require(fastener.IsDone(), "Failed to build RealSense fixture fastener");
    write(root / "realsense-screw.step", fastener.Shape());
}

} // namespace

int main(int argc, char** argv) {
    try {
        require(argc == 2, "Expected the STEP fixture directory");
        fixtures(argv[1]);
        return 0;
    } catch (const Standard_Failure& error) {
        std::cerr << "Open Cascade error: " << error.GetMessageString() << '\n';
    } catch (const std::exception& error) {
        std::cerr << error.what() << '\n';
    }
    return 1;
}
