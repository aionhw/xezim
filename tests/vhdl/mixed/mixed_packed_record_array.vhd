-- A static array of records stored as one packed vector (one driving
-- process, zero-delay field assignments), read from SystemVerilog by a
-- hierarchical name. Its SV value is the record-array layout of the
-- boundary: element 0 and field 0 at the most significant bits.
library ieee;
use ieee.std_logic_1164.all;

entity packed_rec is
  port (
    clk : in std_logic;
    a : in std_logic_vector(3 downto 0);
    y : out std_logic
  );
end entity;

architecture rtl of packed_rec is
  type rec_t is record
    v : std_logic_vector(7 downto 0);
    b : std_logic;
    n : std_logic_vector(0 to 3);
  end record;
  type rarr is array (0 to 3) of rec_t;
  signal m : rarr;
begin
  process (clk)
  begin
    if rising_edge(clk) then
      for i in 0 to 3 loop
        m(i).v <= (others => a(i));
        m(i).b <= not a(i);
        m(i).n <= a;
      end loop;
    end if;
  end process;
  y <= m(0).b;
end architecture;
